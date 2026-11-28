//! Volatile text output. Sequence numbers belong to one writer epoch and never advance the durable journal.
use crate::{Lease, PgStore, RunStatus, Tx, rev, storage};
use ironweave_runtime::{RecoveryError, StoreResult};
use serde::{Deserialize, Serialize};
use sqlx::{Acquire, types::Json};
use std::num::NonZeroUsize;

pub const LIVE_TEXT_BYTES: usize = 4096;
pub const LIVE_BATCH_LIMIT: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveFrame {
    Text {
        attempt: u64,
        output_index: u64,
        content_index: u64,
        delta: String,
    },
    Gap,
}
#[derive(Debug, Clone, Copy)]
pub struct LiveHead {
    pub epoch: u64,
    pub sequence: u64,
    pub status: RunStatus,
}
pub struct LiveBatch {
    pub head: LiveHead,
    pub gap: bool,
    pub frames: Vec<LiveFrame>,
}

pub(crate) async fn clear(tx: &mut Tx<'_>, tenant: &str, run: &str) -> StoreResult<()> {
    // Relay data is optional. Isolate a missing table or contended cleanup from the
    // durable control transaction; status and epoch fence all reads independently.
    let mut cleanup = tx.begin().await.map_err(storage)?;
    let result = async {
        sqlx::query("LOCK TABLE iw_live_frames IN ROW EXCLUSIVE MODE NOWAIT")
            .execute(&mut *cleanup)
            .await?;
        sqlx::query(
            "DELETE FROM iw_live_frames WHERE ctid IN (SELECT ctid FROM iw_live_frames
            WHERE tenant=$1 AND run=$2 FOR UPDATE SKIP LOCKED)",
        )
        .bind(tenant)
        .bind(run)
        .execute(&mut *cleanup)
        .await
    }
    .await;
    if result.is_ok() {
        cleanup.commit().await.map_err(storage)
    } else {
        cleanup.rollback().await.map_err(storage)
    }
}

impl Lease {
    /// Publish up to one batch under this lease. Writes only touch the unlogged ring.
    pub async fn publish_live(
        &self,
        capacity: NonZeroUsize,
        frames: &[LiveFrame],
    ) -> StoreResult<()> {
        if frames.is_empty()
            || frames.len() > capacity.get().min(LIVE_BATCH_LIMIT)
            || frames
                .iter()
                .any(|f| matches!(f,LiveFrame::Text{delta,..} if delta.len()>LIVE_TEXT_BYTES))
        {
            return Err(RecoveryError::Invalid("invalid live output batch".into()));
        }
        let capacity = i64::try_from(capacity.get()).map_err(storage)?;
        let mut tx = self.store.live_transaction().await?;
        self.guard(&mut tx, None).await?;
        sqlx::query("WITH head AS (SELECT COALESCE(MAX(sequence),0) AS last FROM iw_live_frames
            WHERE tenant=$1 AND run=$2 AND epoch=$3)
            INSERT INTO iw_live_frames(tenant,run,epoch,slot,sequence,frame)
            SELECT $1,$2,$3,(last+ord-1)%$4,last+ord,frame FROM head,
            jsonb_array_elements($5) WITH ORDINALITY AS batch(frame,ord)
            ON CONFLICT(tenant,run,epoch,slot) DO UPDATE SET sequence=EXCLUDED.sequence, frame=EXCLUDED.frame")
            .bind(&self.thread().tenant).bind(self.run_id()).bind(self.epoch()).bind(capacity)
            .bind(Json(frames)).execute(&mut *tx).await.map_err(storage)?;
        tx.commit().await.map_err(storage)
    }
}

impl PgStore {
    // Authoritative run and journal operations share this pool with the optional output relay.
    async fn live_transaction(&self) -> StoreResult<Tx<'static>> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        sqlx::query("SELECT set_config('lock_timeout', '100ms', true), set_config('statement_timeout', '250ms', true)")
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        Ok(tx)
    }

    /// Read the authorized high-water mark before acknowledging a new subscription.
    pub async fn live_head(&self, tenant: &str, run: &str) -> StoreResult<LiveHead> {
        let mut tx = self.live_transaction().await?;
        let (epoch,seq,status):(i64,i64,RunStatus)=sqlx::query_as("SELECT r.epoch,
            COALESCE((SELECT MAX(sequence) FROM iw_live_frames f WHERE (f.tenant,f.run,f.epoch)=(r.tenant,r.run,r.epoch) AND r.status='running' AND r.expires>statement_timestamp()),0),
            r.status FROM iw_runs r WHERE r.tenant=$1 AND r.run=$2")
            .bind(tenant).bind(run).fetch_optional(&mut *tx).await.map_err(storage)?.ok_or(RecoveryError::Missing)?;
        tx.commit().await.map_err(storage)?;
        Ok(LiveHead {
            epoch: u64::try_from(epoch).map_err(storage)?,
            sequence: u64::try_from(seq).map_err(storage)?,
            status,
        })
    }

    /// Read one bounded page from a single database snapshot, including takeover and overwrite gaps.
    pub async fn live_after(
        &self,
        tenant: &str,
        run: &str,
        epoch: u64,
        sequence: u64,
    ) -> StoreResult<LiveBatch> {
        #[derive(sqlx::FromRow)]
        struct Row {
            epoch: i64,
            status: RunStatus,
            sequence: Option<i64>,
            frame: Option<Json<LiveFrame>>,
            head: i64,
        }
        let mut tx = self.live_transaction().await?;
        let rows:Vec<Row>=sqlx::query_as("SELECT r.epoch,r.status, f.sequence,f.frame,h.head FROM iw_runs r
            CROSS JOIN LATERAL (SELECT COALESCE(MAX(sequence),0) AS head FROM iw_live_frames
              WHERE (tenant,run,epoch)=(r.tenant,r.run,r.epoch) AND r.status='running' AND r.expires>statement_timestamp()) h
            LEFT JOIN LATERAL (SELECT sequence,frame FROM iw_live_frames WHERE (tenant,run,epoch)=(r.tenant,r.run,r.epoch)
              AND r.status='running' AND r.expires>statement_timestamp() AND sequence > CASE WHEN r.epoch=$3 AND h.head >= $4 THEN $4 ELSE 0 END ORDER BY sequence LIMIT 64) f ON TRUE
            WHERE r.tenant=$1 AND r.run=$2 ORDER BY f.sequence")
            .bind(tenant).bind(run).bind(rev(epoch)?).bind(rev(sequence)?)
            .fetch_all(&mut *tx).await.map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        let first = rows.first().ok_or(RecoveryError::Missing)?;
        let live_epoch = u64::try_from(first.epoch).map_err(storage)?;
        let status = first.status;
        let reset = epoch != live_epoch || rev(sequence)? > first.head;
        let mut gap = reset;
        let mut after = if reset { 0 } else { sequence };
        let mut frames = Vec::new();
        for row in rows {
            if let (Some(seq), Some(Json(frame))) = (row.sequence, row.frame) {
                let seq = u64::try_from(seq).map_err(storage)?;
                gap |= after.checked_add(1) != Some(seq);
                after = seq;
                frames.push(frame);
            }
        }
        Ok(LiveBatch {
            head: LiveHead {
                epoch: live_epoch,
                sequence: after,
                status,
            },
            gap,
            frames,
        })
    }
}
