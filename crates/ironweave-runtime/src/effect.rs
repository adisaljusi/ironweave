//! Persist dispatch intent before crossing the receiver boundary.
//! Receivers enforce the proposed resource version atomically with their mutation.
use crate::{
    Checkpoint, CheckpointStore, ProposedCall, RecoveryError, Review, StoreResult, ThreadKey,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Intent {
    pub operation_key: String,
    pub call: ProposedCall,
    pub keyed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Ready(ProposedCall),
    Dispatched(Intent),
    Reconcile(Intent),
    Receipt { intent: Intent, result: Value },
}
pub enum ReceiverReply {
    Accepted(Value),
    VersionChanged(u64),
}

pub trait EffectReceiver: Send + Sync {
    fn keyed(&self) -> bool;
    /// Host restrictions remaining after tool middleware runs. They take effect in
    /// the same revision as the receiver outcome, including a refreshed review.
    fn effective_grants(&self) -> Option<crate::AgentAllowance> {
        None
    }
    /// A keyed receiver checks for a prior receipt before checking the resource version.
    fn dispatch(&self, intent: &Intent) -> impl Future<Output = StoreResult<ReceiverReply>> + Send;
    /// Inspect an existing operation without creating a new write after cancellation.
    fn receipt(&self, key: &str) -> impl Future<Output = StoreResult<Option<Value>>> + Send;
}

/// Drive one approved call. A retry against an unkeyed receiver never dispatches again.
/// On a stale resource, persist a new interrupt and invalidate the earlier approval.
pub async fn drive_effect<S: CheckpointStore, R: EffectReceiver>(
    store: &S,
    key: &ThreadKey,
    graph: &crate::GraphVersion,
    call_id: &str,
    receiver: &R,
) -> StoreResult<Checkpoint> {
    let cp = store.resume(key, graph).await?;
    if cp.bookkeeping.is_some() {
        return Err(RecoveryError::Incompatible);
    }
    dispatch_at(store, cp, call_id, None, receiver).await
}

/// Drive the saved intent for this agent run. Charge a logical tool only when its first
/// dispatch intent is committed, including when a version conflict needs another review.
pub async fn drive_effect_for_run<S: CheckpointStore, R: EffectReceiver>(
    store: &S,
    key: &ThreadKey,
    graph: &crate::GraphVersion,
    run: &str,
    call_id: &str,
    grants: &crate::AgentAllowance,
    receiver: &R,
) -> StoreResult<Checkpoint> {
    let cp = store.resume(key, graph).await?;
    if cp.run != run || cp.interrupt.is_some() {
        return Err(RecoveryError::Conflict);
    }
    dispatch_at(store, cp, call_id, Some(grants), receiver).await
}

async fn dispatch_at<S: CheckpointStore, R: EffectReceiver>(
    store: &S,
    mut cp: Checkpoint,
    call_id: &str,
    grants: Option<&crate::AgentAllowance>,
    receiver: &R,
) -> StoreResult<Checkpoint> {
    let key = cp.owner.clone();
    let graph = cp.graph.clone();
    let run = cp.run.clone();
    let effect = cp
        .effects
        .get(call_id)
        .cloned()
        .ok_or(RecoveryError::Missing)?;
    let (intent, recovering, permitted) = match effect {
        Effect::Receipt { .. } | Effect::Reconcile(_) => return Ok(cp),
        Effect::Ready(call) => {
            if cp.cancelled {
                return Err(RecoveryError::Conflict);
            }
            let operation_key =
                serde_json::to_string(&(&key.tenant, &key.thread, &cp.run, call_id, cp.revision))
                    .map_err(|e| RecoveryError::Storage(Box::new(e)))?;
            let intent = Intent {
                operation_key,
                call,
                keyed: receiver.keyed(),
            };
            let mut next = cp.advance()?;
            if let Some(grants) = grants {
                let Some(crate::AgentBookkeeping::V1(allowance)) = next.bookkeeping.as_mut() else {
                    return Err(RecoveryError::Incompatible);
                };
                allowance.restrict(grants);
                if !allowance.tools.contains(&intent.call.tool) {
                    return Err(RecoveryError::Invalid(format!(
                        "tool access denied: {}",
                        intent.call.tool
                    )));
                }
                if next.charged_tools.insert(call_id.to_owned()) {
                    allowance
                        .charge(crate::Reservation::Tool(&intent.call.tool))
                        .map_err(|e| RecoveryError::Invalid(e.to_string()))?;
                }
            }
            next.effects
                .insert(call_id.into(), Effect::Dispatched(intent.clone()));
            store.compare_and_swap(&key, cp.revision, &next).await?;
            cp = next;
            (intent, false, true)
        }
        Effect::Dispatched(intent) => {
            let permitted = if let Some(grants) = grants {
                let Some(crate::AgentBookkeeping::V1(spent)) = &cp.bookkeeping else {
                    return Err(RecoveryError::Incompatible);
                };
                grants.tools.contains(&intent.call.tool) && spent.tools.contains(&intent.call.tool)
            } else {
                true
            };
            (intent, true, permitted)
        }
    };
    let compatible = intent.keyed == receiver.keyed();
    if !compatible && grants.is_none() {
        return Err(RecoveryError::Incompatible);
    }
    let reply = if recovering && (!intent.keyed || !permitted || !compatible) {
        None
    } else if recovering && cp.cancelled {
        receiver
            .receipt(&intent.operation_key)
            .await?
            .map(ReceiverReply::Accepted)
    } else {
        match receiver.dispatch(&intent).await {
            Ok(reply) => Some(reply),
            Err(RecoveryError::Receiver(_)) if grants.is_some() && !intent.keyed => None,
            Err(error) => return Err(error),
        }
    };
    loop {
        match cp.effects.get(call_id) {
            Some(Effect::Receipt { intent: seen, .. }) if seen == &intent => return Ok(cp),
            Some(Effect::Reconcile(seen)) if seen == &intent && reply.is_none() => return Ok(cp),
            Some(Effect::Dispatched(seen) | Effect::Reconcile(seen)) if seen == &intent => {}
            _ => return Err(RecoveryError::Conflict),
        }
        let mut next = cp.advance()?;
        if let (Some(crate::AgentBookkeeping::V1(allowance)), Some(effective)) =
            (next.bookkeeping.as_mut(), receiver.effective_grants())
        {
            allowance.restrict(&effective);
        }
        match &reply {
            None => {
                next.effects
                    .insert(call_id.into(), Effect::Reconcile(intent.clone()));
            }
            Some(ReceiverReply::Accepted(result)) => {
                next.completed.insert(call_id.into(), result.clone());
                next.effects.insert(
                    call_id.into(),
                    Effect::Receipt {
                        intent: intent.clone(),
                        result: result.clone(),
                    },
                );
            }
            Some(ReceiverReply::VersionChanged(version)) => {
                next.effects.remove(call_id);
                let mut call = intent.call.clone();
                call.resource_version = Some(*version);
                if !next.cancelled {
                    if next.interrupt.is_some() {
                        return Err(RecoveryError::Conflict);
                    }
                    next.interrupt = Some(Review {
                        owner: key.clone(),
                        run: cp.run.clone(),
                        interrupt: format!("review/{call_id}/{}", next.revision),
                        revision: next.revision,
                        call,
                    });
                }
            }
        }
        match store.compare_and_swap(&key, cp.revision, &next).await {
            Ok(()) => return Ok(next),
            Err(RecoveryError::Conflict) => {
                cp = store.resume(&key, &graph).await?;
                if cp.run != run {
                    return Err(RecoveryError::Conflict);
                }
            }
            Err(error) => return Err(error),
        }
    }
}

/// Prevent further work on this branch while retaining evidence for in-flight effects.
pub async fn cancel_checkpoint<S: CheckpointStore>(
    store: &S,
    key: &ThreadKey,
    run: &str,
    graph: &crate::GraphVersion,
) -> StoreResult<Checkpoint> {
    loop {
        let cp = store.resume(key, graph).await?;
        if cp.run != run {
            return Err(RecoveryError::Conflict);
        }
        if cp.cancelled {
            return Ok(cp);
        }
        let mut next = cp.advance()?;
        next.cancelled = true;
        next.next.clear();
        match store.compare_and_swap(key, cp.revision, &next).await {
            Ok(()) => return Ok(next),
            Err(RecoveryError::Conflict) => continue,
            Err(error) => return Err(error),
        }
    }
}
