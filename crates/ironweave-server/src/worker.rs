//! A worker claims leases, supervises graph children and releases finished work.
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
    let lost = async {
        loop {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if lease.heartbeat(LEASE).await.is_err() {
                break;
            }
        }
    };
    let (result, ()) = tokio::join!(run.wait_until(lost), collector.collect(rx));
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
    let Some(lease) = store.claim(worker, LEASE).await? else {
        return Ok(false);
    };
    let lease = Arc::new(lease);
    match supervise(lease.clone(), work).await {
        Ok(()) | Err(RecoveryError::Conflict) => {}
        Err(e) => {
            if let Ok(cp) = lease.load(lease.thread()).await {
                lease.finish(cp.revision, RunStatus::Failed).await?
            }
            return Err(e);
        }
    }
    Ok(true)
}
