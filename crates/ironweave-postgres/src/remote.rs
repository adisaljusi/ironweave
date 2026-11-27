//! Authorized thread and committed event views for remote clients.
use crate::{PgStore, RunRecord, db_error, storage};
use ironweave_runtime::{RecoveryError, StoreResult, ThreadKey};
use serde_json::Value;
#[derive(sqlx::FromRow)]
struct CursorRow {
    #[sqlx(flatten)]
    run: RunRecord,
    last_cursor: i64,
}
impl PgStore {
    pub async fn ready(&self) -> StoreResult<()> {
        sqlx::query("SELECT 1 FROM iw_threads LIMIT 0")
            .execute(&self.pool)
            .await
            .map_err(storage)?;
        Ok(())
    }
    pub async fn create_thread(&self, key: &ThreadKey) -> StoreResult<()> {
        sqlx::query("INSERT INTO iw_threads(tenant,thread) VALUES ($1,$2)")
            .bind(&key.tenant)
            .bind(&key.thread)
            .execute(&self.pool)
            .await
            .map_err(db_error)?;
        Ok(())
    }
    pub async fn thread_head(&self, key: &ThreadKey) -> StoreResult<i64> {
        sqlx::query_scalar("SELECT head FROM iw_threads WHERE tenant=$1 AND thread=$2")
            .bind(&key.tenant)
            .bind(&key.thread)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?
            .ok_or(RecoveryError::Missing)
    }
    /// The cursor and revision describe one database snapshot, even during a step commit.
    pub async fn run_cursor(&self, tenant: &str, run: &str) -> StoreResult<(RunRecord, i64)> {
        let row =
            sqlx::query_as::<_, CursorRow>("SELECT * FROM iw_runs WHERE tenant=$1 AND run=$2")
                .bind(tenant)
                .bind(run)
                .fetch_optional(&self.pool)
                .await
                .map_err(storage)?
                .ok_or(RecoveryError::Missing)?;
        Ok((row.run, row.last_cursor))
    }
    pub async fn run_artifacts(
        &self,
        tenant: &str,
        run: &str,
        kind: &str,
    ) -> StoreResult<Vec<Value>> {
        self.run(tenant, run).await?;
        sqlx::query_scalar("SELECT payload->'value' FROM iw_events WHERE tenant=$1 AND run=$2 AND payload->>'kind'=$3 ORDER BY cursor")
            .bind(tenant).bind(run).bind(kind).fetch_all(&self.pool).await.map_err(storage)
    }
}
