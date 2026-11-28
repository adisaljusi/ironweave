use crate::{PgStore, RunRecord, RunStatus, Tx, checkpoint, queue, rev, storage};
use ironweave_runtime::{
    Checkpoint, CheckpointStore, Effect, RecoveryError, StoreResult, ThreadKey,
};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone)]
pub struct Lease {
    pub(crate) store: PgStore,
    key: ThreadKey,
    run: String,
    worker: String,
    epoch: i64,
}
impl Lease {
    pub(crate) fn new(store: PgStore, r: RunRecord, worker: &str) -> Self {
        Self {
            store,
            key: ThreadKey::new(r.tenant, r.thread),
            run: r.run,
            worker: worker.into(),
            epoch: r.epoch,
        }
    }
    pub fn thread(&self) -> &ThreadKey {
        &self.key
    }
    pub fn run_id(&self) -> &str {
        &self.run
    }
    pub fn epoch(&self) -> i64 {
        self.epoch
    }

    pub(crate) async fn guard(&self, tx: &mut Tx<'_>, expected: Option<u64>) -> StoreResult<i64> {
        sqlx::query_scalar("SELECT revision FROM iw_runs WHERE tenant=$1 AND run=$2 AND worker=$3 AND epoch=$4
         AND status='running' AND expires>clock_timestamp() AND ($5::bigint IS NULL OR revision=$5) FOR UPDATE")
            .bind(&self.key.tenant).bind(&self.run).bind(&self.worker).bind(self.epoch)
            .bind(expected.map(rev).transpose()?).fetch_optional(&mut **tx).await.map_err(storage)?.ok_or(RecoveryError::Conflict)
    }
    /// Extend this workload's live lease without racing its own checkpoint advances.
    pub async fn heartbeat(&self, duration: Duration) -> StoreResult<()> {
        self.extend(None, duration).await
    }
    pub async fn renew(&self, expected: u64, duration: Duration) -> StoreResult<()> {
        self.extend(Some(expected), duration).await
    }
    async fn extend(&self, expected: Option<u64>, duration: Duration) -> StoreResult<()> {
        let mut tx = self.store.pool.begin().await.map_err(storage)?;
        self.guard(&mut tx, expected).await?;
        sqlx::query("UPDATE iw_runs SET expires=clock_timestamp()+$3::bigint*interval '1 millisecond' WHERE tenant=$1 AND run=$2")
            .bind(&self.key.tenant).bind(&self.run).bind(queue::lease_ms(duration)?).execute(&mut *tx).await.map_err(storage)?;
        tx.commit().await.map_err(storage)
    }
    pub async fn record_event(&self, expected: u64, payload: Value) -> StoreResult<()> {
        let mut tx = self.store.pool.begin().await.map_err(storage)?;
        let revision = self.guard(&mut tx, Some(expected)).await?;
        queue::event(&mut tx, &self.key.tenant, &self.run, revision, payload).await?;
        tx.commit().await.map_err(storage)
    }
    pub async fn complete(&self, expected: u64) -> StoreResult<()> {
        self.finish(expected, RunStatus::Completed).await
    }
    /// Park a run waiting for a decision, or record its terminal outcome once.
    pub async fn finish(&self, expected: u64, status: RunStatus) -> StoreResult<()> {
        self.finish_outcome(expected, status, None).await
    }
    /// Publish a failed binding without changing the saved graph or dispatch history.
    pub async fn incompatible(&self, cp: &Checkpoint) -> StoreResult<()> {
        if cp.owner != self.key || cp.run != self.run {
            return Err(RecoveryError::Conflict);
        }
        let uncertain = cp
            .effects
            .values()
            .any(|effect| matches!(effect, Effect::Dispatched(_) | Effect::Reconcile(_)));
        let status = if uncertain {
            RunStatus::Paused
        } else {
            RunStatus::Failed
        };
        self.finish_outcome(
            cp.revision,
            status,
            Some(json!({"kind":"incompatible_definition","graph":cp.graph})),
        )
        .await
    }
    async fn finish_outcome(
        &self,
        expected: u64,
        status: RunStatus,
        error: Option<Value>,
    ) -> StoreResult<()> {
        let mut tx = self.store.pool.begin().await.map_err(storage)?;
        let prior:Option<RunStatus>=sqlx::query_scalar("SELECT status FROM iw_runs WHERE tenant=$1 AND run=$2 AND epoch=$3 AND worker=$4 AND revision=$5 FOR UPDATE")
            .bind(&self.key.tenant).bind(&self.run).bind(self.epoch).bind(&self.worker).bind(rev(expected)?)
            .fetch_optional(&mut *tx).await.map_err(storage)?;
        if prior == Some(status)
            && matches!(
                status,
                RunStatus::Completed | RunStatus::Cancelled | RunStatus::Failed | RunStatus::Paused
            )
        {
            return Ok(());
        }
        let revision = self.guard(&mut tx, Some(expected)).await?;
        let cp = checkpoint::read(&mut *tx, &self.key, Some(expected)).await?;
        let valid = match status {
            RunStatus::Completed => {
                !cp.cancelled
                    && cp.interrupt.is_none()
                    && cp.next.is_empty()
                    && cp
                        .effects
                        .values()
                        .all(|e| matches!(e, Effect::Receipt { .. }))
            }
            RunStatus::Paused => {
                !cp.cancelled
                    && (cp.interrupt.is_some()
                        || cp
                            .effects
                            .values()
                            .any(|e| matches!(e, Effect::Reconcile(_) | Effect::Dispatched(_))))
            }
            RunStatus::Cancelled => cp.cancelled,
            RunStatus::Failed => true,
            RunStatus::Queued | RunStatus::Running => false,
        };
        if !valid {
            return Err(RecoveryError::Conflict);
        }
        crate::live::clear(&mut tx, &self.key.tenant, &self.run).await?;
        let pause_reason = if status != RunStatus::Paused {
            None
        } else if cp.interrupt.is_some() {
            Some("awaiting_approval")
        } else if error.is_some()
            || cp.effects.values().any(|effect| match effect {
                Effect::Reconcile(_) => true,
                Effect::Dispatched(intent) => !intent.keyed,
                Effect::Ready(_) | Effect::Receipt { .. } => false,
            })
        {
            Some("reconciliation")
        } else {
            Some("retryable")
        };
        sqlx::query("UPDATE iw_runs SET status=$3, error=$4, pause_reason=$5, expires=NULL WHERE tenant=$1 AND run=$2")
            .bind(&self.key.tenant)
            .bind(&self.run)
            .bind(status)
            .bind(&error)
            .bind(pause_reason)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        queue::event(
            &mut tx,
            &self.key.tenant,
            &self.run,
            revision,
            json!({"kind":status,"error":error,"pause_reason":pause_reason}),
        )
        .await?;
        tx.commit().await.map_err(storage)
    }
    async fn read(&self, key: &ThreadKey, at: Option<u64>) -> StoreResult<Checkpoint> {
        if key != &self.key {
            return Err(RecoveryError::Conflict);
        }
        let mut tx = self.store.pool.begin().await.map_err(storage)?;
        let head = self.guard(&mut tx, None).await?;
        let revision = at.unwrap_or(u64::try_from(head).map_err(storage)?);
        let cp = checkpoint::read(&mut *tx, key, Some(revision)).await?;
        if cp.run != self.run {
            return Err(RecoveryError::Conflict);
        }
        Ok(cp)
    }
}
impl CheckpointStore for Lease {
    async fn load(&self, key: &ThreadKey) -> StoreResult<Checkpoint> {
        self.read(key, None).await
    }
    async fn load_revision(&self, key: &ThreadKey, at: u64) -> StoreResult<Checkpoint> {
        self.read(key, Some(at)).await
    }
    async fn compare_and_swap(
        &self,
        key: &ThreadKey,
        expected: u64,
        next: &Checkpoint,
    ) -> StoreResult<()> {
        if key != &self.key || next.run != self.run {
            return Err(RecoveryError::Conflict);
        }
        let mut tx = self.store.pool.begin().await.map_err(storage)?;
        self.guard(&mut tx, Some(expected)).await?;
        checkpoint::append(&mut tx, key, expected, next).await?;
        sqlx::query("UPDATE iw_runs SET revision=$3 WHERE tenant=$1 AND run=$2")
            .bind(&key.tenant)
            .bind(&self.run)
            .bind(rev(next.revision)?)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        queue::event(
            &mut tx,
            &key.tenant,
            &self.run,
            rev(next.revision)?,
            json!({"kind":"checkpoint"}),
        )
        .await?;
        tx.commit().await.map_err(storage)
    }
}
