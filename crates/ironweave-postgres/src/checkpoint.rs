use crate::{PgStore, Tx, rev, storage};
use ironweave_runtime::{Checkpoint, CheckpointStore, RecoveryError, StoreResult, ThreadKey};
use sqlx::types::Json;

pub(crate) async fn read<'a>(
    executor: impl sqlx::Executor<'a, Database = sqlx::Postgres>,
    key: &ThreadKey,
    revision: Option<u64>,
) -> StoreResult<Checkpoint> {
    let (format, payload): (i32, serde_json::Value) = sqlx::query_as(
        "SELECT format,snapshot FROM iw_checkpoints WHERE tenant=$1 AND thread=$2
             AND ($3::bigint IS NULL OR revision=$3) ORDER BY revision DESC LIMIT 1",
    )
    .bind(&key.tenant)
    .bind(&key.thread)
    .bind(revision.map(rev).transpose()?)
    .fetch_optional(executor)
    .await
    .map_err(storage)?
    .ok_or(RecoveryError::Missing)?;
    if format != 1 {
        return Err(RecoveryError::Format(i64::from(format)));
    }
    let cp: Checkpoint = serde_json::from_value(payload).map_err(storage)?;
    cp.verify_owner(key)?;
    Ok(cp)
}

pub(crate) async fn lock_thread(tx: &mut Tx<'_>, key: &ThreadKey) -> StoreResult<bool> {
    sqlx::query("INSERT INTO iw_threads(tenant,thread) VALUES ($1,$2) ON CONFLICT DO NOTHING")
        .bind(&key.tenant)
        .bind(&key.thread)
        .execute(&mut **tx)
        .await
        .map_err(storage)?;
    sqlx::query_scalar("SELECT managed FROM iw_threads WHERE tenant=$1 AND thread=$2 FOR UPDATE")
        .bind(&key.tenant)
        .bind(&key.thread)
        .fetch_one(&mut **tx)
        .await
        .map_err(storage)
}

pub(crate) async fn append(
    tx: &mut Tx<'_>,
    key: &ThreadKey,
    expected: u64,
    next: &Checkpoint,
) -> StoreResult<()> {
    next.verify_owner(key)?;
    if expected.checked_add(1) != Some(next.revision) {
        return Err(RecoveryError::Conflict);
    }
    let updated =
        sqlx::query("UPDATE iw_threads SET head=$4 WHERE tenant=$1 AND thread=$2 AND head=$3")
            .bind(&key.tenant)
            .bind(&key.thread)
            .bind(rev(expected)?)
            .bind(rev(next.revision)?)
            .execute(&mut **tx)
            .await
            .map_err(storage)?;
    if updated.rows_affected() != 1 {
        return Err(RecoveryError::Conflict);
    }
    sqlx::query("INSERT INTO iw_checkpoints(tenant,thread,revision,snapshot) VALUES ($1,$2,$3,$4)")
        .bind(&key.tenant)
        .bind(&key.thread)
        .bind(rev(next.revision)?)
        .bind(Json(next))
        .execute(&mut **tx)
        .await
        .map_err(storage)?;
    Ok(())
}

impl CheckpointStore for PgStore {
    async fn load(&self, key: &ThreadKey) -> StoreResult<Checkpoint> {
        read(&self.pool, key, None).await
    }
    async fn load_revision(&self, key: &ThreadKey, revision: u64) -> StoreResult<Checkpoint> {
        read(&self.pool, key, Some(revision)).await
    }
    async fn compare_and_swap(
        &self,
        key: &ThreadKey,
        expected: u64,
        next: &Checkpoint,
    ) -> StoreResult<()> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        if lock_thread(&mut tx, key).await? {
            return Err(RecoveryError::Conflict);
        }
        append(&mut tx, key, expected, next).await?;
        tx.commit().await.map_err(storage)
    }
}
