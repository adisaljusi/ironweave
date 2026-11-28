//! PostgreSQL storage for standalone checkpoints and lease-fenced worker execution.
mod checkpoint;
mod control;
mod lease;
mod live;
pub use live::{LIVE_BATCH_LIMIT, LIVE_TEXT_BYTES, LiveBatch, LiveFrame, LiveHead};
mod queue;
mod remote;
mod store;

use ironweave_runtime::{RecoveryError, StoreResult};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{error::Error, time::Duration};

pub use lease::Lease;
pub use queue::{Event, RunRecord, RunStatus};

#[derive(Clone)]
pub struct PgStore {
    pool: PgPool,
}

impl PgStore {
    pub async fn connect(url: &str) -> StoreResult<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .acquire_timeout(Duration::from_secs(10))
            .connect(url)
            .await
            .map_err(storage)?;
        Self::from_pool(pool).await
    }

    /// Migrate the pool's current schema. All connections must share its search path.
    pub async fn from_pool(pool: PgPool) -> StoreResult<Self> {
        sqlx::migrate!().run(&pool).await.map_err(storage)?;
        Ok(Self { pool })
    }
}
type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;
fn storage(error: impl Error + Send + Sync + 'static) -> RecoveryError {
    RecoveryError::Storage(Box::new(error))
}
fn db_error(e: sqlx::Error) -> RecoveryError {
    if e.as_database_error()
        .is_some_and(|db| db.is_unique_violation())
    {
        RecoveryError::Conflict
    } else {
        storage(e)
    }
}
fn rev(value: u64) -> StoreResult<i64> {
    i64::try_from(value).map_err(|_| RecoveryError::Conflict)
}
