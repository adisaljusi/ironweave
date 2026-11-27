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
    let mut cp = store.resume(key, graph).await?;
    let effect = cp
        .effects
        .get(call_id)
        .cloned()
        .ok_or(RecoveryError::Missing)?;
    let (intent, recovering) = match effect {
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
            next.effects
                .insert(call_id.into(), Effect::Dispatched(intent.clone()));
            store.compare_and_swap(key, cp.revision, &next).await?;
            cp = next;
            (intent, false)
        }
        Effect::Dispatched(intent) => (intent, true),
    };
    if intent.keyed != receiver.keyed() {
        return Err(RecoveryError::Incompatible);
    }
    let reply = if recovering && !intent.keyed {
        None
    } else if recovering && cp.cancelled {
        receiver
            .receipt(&intent.operation_key)
            .await?
            .map(ReceiverReply::Accepted)
    } else {
        Some(receiver.dispatch(&intent).await?)
    };
    loop {
        match cp.effects.get(call_id) {
            Some(Effect::Receipt { intent: seen, .. }) if seen == &intent => return Ok(cp),
            Some(Effect::Reconcile(seen)) if seen == &intent && reply.is_none() => return Ok(cp),
            Some(Effect::Dispatched(seen) | Effect::Reconcile(seen)) if seen == &intent => {}
            _ => return Err(RecoveryError::Conflict),
        }
        let mut next = cp.advance()?;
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
                call.resource_version = *version;
                next.interrupt = Some(Review {
                    owner: key.clone(),
                    run: cp.run.clone(),
                    interrupt: format!("review/{call_id}/{}", next.revision),
                    revision: next.revision,
                    call,
                });
            }
        }
        match store.compare_and_swap(key, cp.revision, &next).await {
            Ok(()) => return Ok(next),
            Err(RecoveryError::Conflict) => {
                cp = store.resume(key, graph).await?;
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
