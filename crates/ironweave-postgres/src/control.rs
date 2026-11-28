use crate::{PgStore, RunRecord, checkpoint, queue, rev, storage};
use ironweave_runtime::{Checkpoint, Decision, RecoveryError, Review, StoreResult, ThreadKey};
use serde_json::{Value, json};

impl PgStore {
    /// A client decision consumes the observed review and invalidates the previous worker.
    pub async fn decide(
        &self,
        seen: &RunRecord,
        review: &Review,
        decision: Decision,
        validate: impl FnOnce(&Value) -> StoreResult<Value>,
    ) -> StoreResult<()> {
        self.decide_with(seen, |cp| cp.decide(review, decision, validate))
            .await
    }
    /// Explicitly retry a keyed delivery parked after a lost reply. Requeue the original
    /// checkpoint and operation key. Stale epochs, revisions and all other dispositions conflict.
    pub async fn retry_delivery(&self, seen: &RunRecord) -> StoreResult<()> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let changed = sqlx::query("UPDATE iw_runs SET status='queued', pause_reason=NULL, epoch=epoch+1, worker=NULL, expires=NULL
              WHERE tenant=$1 AND thread=$2 AND run=$3 AND epoch=$4 AND revision=$5
                AND status='paused' AND pause_reason='retryable' AND error IS NULL")
            .bind(&seen.tenant).bind(&seen.thread).bind(&seen.run).bind(seen.epoch).bind(seen.revision)
            .execute(&mut *tx).await.map_err(storage)?;
        if changed.rows_affected() != 1 {
            return Err(RecoveryError::Conflict);
        }
        crate::live::clear(&mut tx, &seen.tenant, &seen.run).await?;
        queue::event(
            &mut tx,
            &seen.tenant,
            &seen.run,
            seen.revision,
            json!({"kind":"retry"}),
        )
        .await?;
        tx.commit().await.map_err(storage)
    }

    pub async fn cancel(&self, seen: &RunRecord) -> StoreResult<()> {
        self.decide_with(seen, |cp| {
            if cp.cancelled {
                return Err(RecoveryError::Conflict);
            }
            let mut next = cp.advance()?;
            next.cancelled = true;
            next.next.clear();
            Ok(next)
        })
        .await
    }
    /// Consume exactly the checkpoint observed by the caller and requeue in one transaction.
    pub async fn decide_with(
        &self,
        seen: &RunRecord,
        transition: impl FnOnce(Checkpoint) -> StoreResult<Checkpoint>,
    ) -> StoreResult<()> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let key = ThreadKey::new(&seen.tenant, &seen.thread);
        let revision = u64::try_from(seen.revision).map_err(storage)?;
        let updated=sqlx::query("UPDATE iw_runs SET status='queued', error=NULL, pause_reason=NULL, epoch=epoch+1, worker=NULL, expires=NULL, revision=revision+1
          WHERE tenant=$1 AND run=$2 AND thread=$3 AND epoch=$4 AND revision=$5 AND status IN ('running','paused','queued')")
            .bind(&key.tenant).bind(&seen.run).bind(&key.thread).bind(seen.epoch).bind(seen.revision)
            .execute(&mut *tx).await.map_err(storage)?;
        if updated.rows_affected() != 1 {
            return Err(RecoveryError::Conflict);
        }
        let cp = checkpoint::read(&mut *tx, &key, Some(revision)).await?;
        let next = transition(cp)?;
        if next.run != seen.run {
            return Err(RecoveryError::Conflict);
        }
        checkpoint::append(&mut tx, &key, revision, &next).await?;
        crate::live::clear(&mut tx, &seen.tenant, &seen.run).await?;
        queue::event(
            &mut tx,
            &key.tenant,
            &seen.run,
            rev(next.revision)?,
            json!({"kind":"control"}),
        )
        .await?;
        tx.commit().await.map_err(storage)
    }
}
