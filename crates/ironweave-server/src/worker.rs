//! A worker claims leases, supervises graph children and releases finished work.
mod live;
use crate::workload::Workload;
use ironweave_observe::Collector;
use ironweave_postgres::{Lease, PgStore, RunStatus};
use ironweave_runtime::{
    Checkpoint, CheckpointStore, Effect, RecoveryError, RunLimits, StoreResult,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{num::NonZeroUsize, sync::Arc, time::Duration};

const LEASE: Duration = Duration::from_secs(15);
fn parked(cp: &Checkpoint) -> Option<RunStatus> {
    if cp.cancelled {
        Some(RunStatus::Cancelled)
    } else if cp.interrupt.is_some()
        || cp
            .effects
            .values()
            .any(|e| matches!(e, Effect::Reconcile(_)))
    {
        Some(RunStatus::Paused)
    } else if cp.next.is_empty() {
        Some(RunStatus::Completed)
    } else {
        None
    }
}
async fn supervise(lease: Arc<Lease>, work: &dyn Workload) -> StoreResult<()> {
    let key = lease.thread();
    let cp = lease.load(key).await?;
    if let Some(status) = parked(&cp) {
        return lease.finish(cp.revision, status).await;
    }
    let cap = NonZeroUsize::new(256).expect("positive capacity");
    let mut collector = Collector::new(&key.tenant, cap, vec![]);
    let (sink, rx) = collector.channel(cap);
    let graph = work.build(lease.clone(), sink).await?;
    let nodes = graph
        .topology()
        .map(|(id, edges)| json!({"id":id,"edges":edges}))
        .collect::<Vec<_>>();
    let meta =
        json!({"graph":cp.graph.graph,"schema":cp.graph.schema,"entry":work.entry(),"nodes":nodes});
    lease
        .record_event(cp.revision, json!({"kind":"graph","value":meta}))
        .await?;
    let (run, _) = graph
        .resume_checkpoint(lease.clone(), key.clone(), RunLimits::default())
        .await?;
    drop(graph);
    // Observe revocation even while a node is parked in host I/O. Revision may move
    // concurrently with a heartbeat, so renew against the current locked row.
    let (result, ()) = tokio::join!(run.wait_until(lease_lost(&lease)), collector.collect(rx));
    let cp = lease.load(key).await?;
    let mut spans = collector.spans().clone();
    // An executor invocation restarts its operation counter when a paused run resumes.
    let invocation_id = |id: &str| {
        let digest = Sha256::new()
            .chain_update(lease.epoch().to_be_bytes())
            .chain_update(id.as_bytes())
            .finalize();
        format!("{digest:x}")[..16].to_owned()
    };
    for span in &mut spans {
        span.span_id = invocation_id(&span.span_id);
        span.parent_span_id = span.parent_span_id.as_deref().map(invocation_id);
    }
    lease
        .record_event(cp.revision, json!({"kind":"trace","value":spans}))
        .await?;
    let status = match result.status {
        ironweave_runtime::RunStatus::Succeeded => parked(&cp).ok_or(RecoveryError::Conflict)?,
        ironweave_runtime::RunStatus::Failed(_) => RunStatus::Failed,
        ironweave_runtime::RunStatus::Running => return Err(RecoveryError::Conflict),
    };
    lease.finish(cp.revision, status).await
}
/// Run one claimed job. False means this poll found no runnable work.
pub async fn tick(store: &PgStore, work: &dyn Workload, worker: &str) -> StoreResult<bool> {
    poll(store, None, Some(work), worker, |lease| lease).await
}

/// Claim one job and select the host by the checkpoint's pinned definition and schema.
pub async fn tick_registered(
    store: &PgStore,
    registry: &crate::registry::Registry,
    worker: &str,
) -> StoreResult<bool> {
    tick_registered_with(store, registry, worker, |lease| lease).await
}

/// Decorate the fenced checkpoint handle used by the registered agent. The original lease
/// still owns heartbeats, cancellation, and final status.
pub async fn tick_registered_with<S: CheckpointStore + 'static>(
    store: &PgStore,
    registry: &crate::registry::Registry,
    worker: &str,
    wrap: impl FnOnce(Arc<Lease>) -> Arc<S>,
) -> StoreResult<bool> {
    poll(
        store,
        Some(registry),
        registry.default.as_deref(),
        worker,
        wrap,
    )
    .await
}

async fn poll<S: CheckpointStore + 'static>(
    store: &PgStore,
    registry: Option<&crate::registry::Registry>,
    default: Option<&dyn Workload>,
    worker: &str,
    wrap: impl FnOnce(Arc<Lease>) -> Arc<S>,
) -> StoreResult<bool> {
    let Some(lease) = store.claim(worker, LEASE).await? else {
        return Ok(false);
    };
    let lease = Arc::new(lease);
    let result = async {
        let cp = lease.load(lease.thread()).await?;
        if let Some(host) = registry.and_then(|r| r.resolve(&cp.graph)) {
            run_agent(host, &lease, wrap(lease.clone()), &cp).await
        } else if let Some(work) =
            default.filter(|w| cp.bookkeeping.is_none() && w.version() == cp.graph)
        {
            supervise(lease.clone(), work).await
        } else {
            Err(RecoveryError::Incompatible)
        }
    }
    .await;
    let resolution = async {
        match result {
            Ok(()) | Err(RecoveryError::Conflict) => Ok(()),
            Err(RecoveryError::Incompatible) => {
                let current = lease.load(lease.thread()).await?;
                lease.incompatible(&current).await
            }
            Err(error) => {
                let current = lease.load(lease.thread()).await?;
                let unresolved = current
                    .effects
                    .values()
                    .any(|effect| matches!(effect, Effect::Dispatched(_) | Effect::Reconcile(_)));
                lease
                    .finish(
                        current.revision,
                        if unresolved {
                            RunStatus::Paused
                        } else {
                            RunStatus::Failed
                        },
                    )
                    .await?;
                Err(error)
            }
        }
    }
    .await;
    match resolution {
        Ok(()) | Err(RecoveryError::Conflict) => {}
        Err(error) => return Err(error),
    }
    Ok(true)
}

async fn run_agent<S: CheckpointStore + 'static>(
    host: &crate::registry::Registered,
    lease: &Arc<Lease>,
    store: Arc<S>,
    cp: &Checkpoint,
) -> StoreResult<()> {
    use ironweave::agent::DurableAgentOutcome;
    let config = (host.config)(cp);
    let capacity = config.limits.event_capacity;
    let mut run = host
        .definition
        .resume(store, cp.owner.clone(), config)
        .await
        .map_err(crate::registry::agent_error)?;
    let observer = run.take_observer();
    let wait = run.wait_until(lease_lost(lease));
    tokio::pin!(wait);
    let outcome = if let Some(observer) = observer {
        tokio::select! {
            biased;
            result=&mut wait => result,
            ()=live::relay(lease,observer,capacity) => wait.await,
        }
    } else {
        wait.await
    }
    .map_err(crate::registry::agent_error)?;
    let status = match outcome {
        DurableAgentOutcome::Completed(_) => RunStatus::Completed,
        DurableAgentOutcome::PendingApproval(_)
        | DurableAgentOutcome::Reconciliation(_)
        | DurableAgentOutcome::Retryable(_) => RunStatus::Paused,
        DurableAgentOutcome::Cancelled => RunStatus::Cancelled,
        DurableAgentOutcome::Failed(_) => RunStatus::Failed,
    };
    let current = lease.load(lease.thread()).await?;
    lease.finish(current.revision, status).await
}

async fn lease_lost(lease: &Lease) {
    loop {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if lease.heartbeat(LEASE).await.is_err() {
            break;
        }
    }
}
