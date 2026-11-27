//! SQLite checkpoint history and cross-thread memory. Opening an older supported file
//! migrates its schema atomically to v4. An unknown database version is rejected before any schema or data write.
use ironweave_runtime::{Checkpoint, CheckpointStore, RecoveryError, StoreResult, ThreadKey};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::path::Path;

mod store;
pub use store::SqliteMemoryStore;

#[derive(Clone)]
pub struct SqliteCheckpoints {
    pool: SqlitePool,
}

fn storage(err: impl std::error::Error + Send + Sync + 'static) -> RecoveryError {
    RecoveryError::Storage(Box::new(err))
}

async fn open_pool(path: impl AsRef<Path>) -> StoreResult<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .map_err(storage)?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(storage)?;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut *tx)
        .await
        .map_err(storage)?;
    match version {
        0..=4 => {}
        unsupported => return Err(RecoveryError::Format(unsupported)),
    }
    if version == 0 {
        sqlx::raw_sql(include_str!("../migrations/0001_checkpoints.sql"))
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
    }
    if version < 2 {
        sqlx::raw_sql(include_str!("../migrations/0002_cancellation.sql"))
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
    }
    if version < 3 {
        sqlx::raw_sql(include_str!("../migrations/0003_review_owner.sql"))
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
    }
    if version < 4 {
        sqlx::raw_sql(include_str!("../migrations/0004_memory.sql"))
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
    }
    tx.commit().await.map_err(storage)?;
    Ok(pool)
}
impl SqliteCheckpoints {
    pub async fn open(path: impl AsRef<Path>) -> StoreResult<Self> {
        Ok(Self {
            pool: open_pool(path).await?,
        })
    }
    async fn read(&self, key: &ThreadKey, revision: Option<i64>) -> StoreResult<Checkpoint> {
        let row:Option<String>=sqlx::query_scalar("SELECT payload FROM checkpoints WHERE tenant=? AND thread=? AND (? IS NULL OR revision=?) ORDER BY revision DESC LIMIT 1")
            .bind(&key.tenant).bind(&key.thread).bind(revision).bind(revision).fetch_optional(&self.pool).await.map_err(storage)?;
        let checkpoint: Checkpoint =
            serde_json::from_str(&row.ok_or(RecoveryError::Missing)?).map_err(storage)?;
        checkpoint.verify_owner(key)?;
        Ok(checkpoint)
    }
}
impl CheckpointStore for SqliteCheckpoints {
    async fn load(&self, key: &ThreadKey) -> StoreResult<Checkpoint> {
        self.read(key, None).await
    }
    async fn load_revision(&self, key: &ThreadKey, revision: u64) -> StoreResult<Checkpoint> {
        self.read(key, Some(i64::try_from(revision).map_err(storage)?))
            .await
    }
    async fn compare_and_swap(
        &self,
        key: &ThreadKey,
        expected: u64,
        next: &Checkpoint,
    ) -> StoreResult<()> {
        next.verify_owner(key)?;
        if expected.checked_add(1) != Some(next.revision) {
            return Err(RecoveryError::Conflict);
        }
        let affected=sqlx::query("INSERT INTO checkpoints(tenant,thread,revision,payload) SELECT ?,?,?,? WHERE (SELECT COALESCE(MAX(revision),0) FROM checkpoints WHERE tenant=? AND thread=?)=?")
            .bind(&key.tenant).bind(&key.thread).bind(i64::try_from(next.revision).map_err(storage)?)
            .bind(serde_json::to_string(next).map_err(storage)?).bind(&key.tenant).bind(&key.thread).bind(i64::try_from(expected).map_err(storage)?)
            .execute(&self.pool).await.map_err(storage)?.rows_affected();
        if affected == 1 {
            Ok(())
        } else {
            Err(RecoveryError::Conflict)
        }
    }
}
