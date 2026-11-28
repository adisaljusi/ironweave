use crate::{Lease, PgStore, Tx, checkpoint, db_error, rev, storage};
use ironweave_runtime::{Checkpoint, RecoveryError, StoreResult, ThreadKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Queued,
    Running,
    Paused,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, FromRow, Serialize, Deserialize)]
pub struct RunRecord {
    pub tenant: String,
    pub thread: String,
    pub run: String,
    pub status: RunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_reason: Option<String>,
    pub epoch: i64,
    pub revision: i64,
}
#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct Event {
    pub cursor: i64,
    pub revision: i64,
    pub payload: Value,
}

pub(crate) async fn event(
    tx: &mut Tx<'_>,
    tenant: &str,
    run: &str,
    revision: i64,
    payload: Value,
) -> StoreResult<()> {
    sqlx::query(
        "WITH counter AS (
           UPDATE iw_runs SET last_cursor=last_cursor+1 WHERE tenant=$1 AND run=$2 RETURNING last_cursor
         ) INSERT INTO iw_events(tenant,run,revision,payload,cursor)
           SELECT $1,$2,$3,$4,last_cursor FROM counter"
    )
        .bind(tenant)
        .bind(run)
        .bind(revision)
        .bind(payload)
        .execute(&mut **tx)
        .await
        .map_err(storage)?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InputMode {
    Exact,
    Overlay,
    Registered,
}

impl PgStore {
    /// The tenant-scoped request key identifies the submitted checkpoint input.
    /// The caller's candidate run ID may differ on retry. Unkeyed starts always require a new ID.
    pub async fn submit(
        &self,
        initial: &Checkpoint,
        request_key: Option<&str>,
    ) -> StoreResult<RunRecord> {
        let mut body = serde_json::to_value(initial).map_err(storage)?;
        body.as_object_mut()
            .ok_or(RecoveryError::Conflict)?
            .remove("run");
        self.submit_inner(initial, request_key, body, InputMode::Exact, |fresh| {
            fresh.state.clone_from(&initial.state);
            if fresh != initial {
                return Err(RecoveryError::Conflict);
            }
            Ok(())
        })
        .await
    }

    /// Atomically bind the wire request (including its thread) before resolving a new turn.
    /// Input fields overlay the previous committed state only for a fresh submission.
    pub async fn submit_input(
        &self,
        initial: &Checkpoint,
        request_key: &str,
        request: Value,
    ) -> StoreResult<RunRecord> {
        self.submit_inner(
            initial,
            Some(request_key),
            request,
            InputMode::Overlay,
            |fresh| {
                fresh.state.extend(initial.state.clone());
                Ok(())
            },
        )
        .await
    }

    /// Prepare host-owned input once, after idempotency and active-thread checks.
    pub async fn submit_initialized(
        &self,
        initial: &Checkpoint,
        request_key: &str,
        request: Value,
        initialize: impl FnOnce(&mut Checkpoint) -> StoreResult<()>,
    ) -> StoreResult<RunRecord> {
        self.submit_inner(
            initial,
            Some(request_key),
            request,
            InputMode::Registered,
            initialize,
        )
        .await
    }
    async fn submit_inner(
        &self,
        initial: &Checkpoint,
        request_key: Option<&str>,
        body: Value,
        mode: InputMode,
        initialize: impl FnOnce(&mut Checkpoint) -> StoreResult<()>,
    ) -> StoreResult<RunRecord> {
        let key = &initial.owner;
        let mut tx = self.pool.begin().await.map_err(storage)?;
        if let Some(id) = request_key {
            // Serialize absent keys too, before choosing which candidate run wins.
            sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1),hashtext($2))")
                .bind(&key.tenant)
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
            let existing: Option<(String, Value)> = sqlx::query_as(
                "SELECT run,submission FROM iw_runs WHERE tenant=$1 AND request_key=$2",
            )
            .bind(&key.tenant)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?;
            if let Some((run, submitted)) = existing {
                if body != submitted {
                    return Err(RecoveryError::Conflict);
                }
                tx.commit().await.map_err(storage)?;
                return self.run(&key.tenant, &run).await;
            }
        }
        let revision = rev(initial.revision)?;
        let expected = initial
            .revision
            .checked_sub(1)
            .ok_or(RecoveryError::Conflict)?;
        checkpoint::lock_thread(&mut tx, key).await?;
        let active:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM iw_runs WHERE tenant=$1 AND thread=$2 AND status IN ('queued','running','paused'))")
            .bind(&key.tenant).bind(&key.thread).fetch_one(&mut *tx).await.map_err(storage)?;
        if active {
            return Err(RecoveryError::Conflict);
        }
        if mode == InputMode::Registered && expected > 0 {
            let completed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM iw_runs WHERE tenant=$1 AND thread=$2 AND revision=$3 AND status='completed')")
                .bind(&key.tenant).bind(&key.thread).bind(rev(expected)?).fetch_one(&mut *tx).await.map_err(storage)?;
            if !completed {
                return Err(RecoveryError::Conflict);
            }
        }
        let mut fresh = if expected > 0 {
            checkpoint::read(&mut *tx, key, Some(expected))
                .await
                .map_err(|error| match error {
                    RecoveryError::Missing if mode != InputMode::Exact => RecoveryError::Conflict,
                    other => other,
                })?
                .new_turn(&initial.run, initial.next.clone())?
        } else {
            Checkpoint::new_input(
                key.clone(),
                initial.run.clone(),
                initial.graph.clone(),
                initial.next.clone(),
            )
        };
        // The host supplies input state. A new run cannot import decisions or effect receipts.
        if mode != InputMode::Exact && fresh.graph != initial.graph {
            return Err(RecoveryError::Incompatible);
        }
        initialize(&mut fresh)?;
        checkpoint::append(&mut tx, key, expected, &fresh).await?;
        sqlx::query("UPDATE iw_threads SET managed=true WHERE tenant=$1 AND thread=$2")
            .bind(&key.tenant)
            .bind(&key.thread)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        let row = sqlx::query_as(
            "INSERT INTO iw_runs(tenant,thread,run,request_key,submission,revision,status)
             VALUES($1,$2,$3,$4,$5,$6,'queued') RETURNING *",
        )
        .bind(&key.tenant)
        .bind(&key.thread)
        .bind(&initial.run)
        .bind(request_key)
        .bind(body)
        .bind(revision)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        event(
            &mut tx,
            &key.tenant,
            &initial.run,
            revision,
            json!({"kind":"queued"}),
        )
        .await?;
        tx.commit().await.map_err(storage)?;
        Ok(row)
    }

    pub async fn run(&self, tenant: &str, run: &str) -> StoreResult<RunRecord> {
        sqlx::query_as("SELECT * FROM iw_runs WHERE tenant=$1 AND run=$2")
            .bind(tenant)
            .bind(run)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?
            .ok_or(RecoveryError::Missing)
    }
    pub async fn threads(&self, tenant: &str) -> StoreResult<Vec<String>> {
        sqlx::query_scalar("SELECT thread FROM iw_threads WHERE tenant=$1 ORDER BY thread")
            .bind(tenant)
            .fetch_all(&self.pool)
            .await
            .map_err(storage)
    }
    pub async fn runs(&self, key: &ThreadKey) -> StoreResult<Vec<RunRecord>> {
        sqlx::query_as("SELECT * FROM iw_runs WHERE tenant=$1 AND thread=$2 ORDER BY queued_at,run")
            .bind(&key.tenant)
            .bind(&key.thread)
            .fetch_all(&self.pool)
            .await
            .map_err(storage)
    }
    pub async fn events(&self, tenant: &str, run: &str, after: i64) -> StoreResult<Vec<Event>> {
        self.run(tenant, run).await?;
        sqlx::query_as("SELECT cursor,revision,payload FROM iw_events WHERE tenant=$1 AND run=$2 AND cursor>$3 ORDER BY cursor LIMIT 256")
            .bind(tenant).bind(run).bind(after).fetch_all(&self.pool).await.map_err(storage)
    }
    pub async fn claim(&self, worker: &str, duration: Duration) -> StoreResult<Option<Lease>> {
        let millis = lease_ms(duration)?;
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let row:Option<RunRecord>=sqlx::query_as("WITH candidate AS (
          SELECT tenant,run FROM iw_runs WHERE status='queued' OR (status='running' AND expires<=clock_timestamp())
          ORDER BY queued_at,tenant,run FOR UPDATE SKIP LOCKED LIMIT 1)
          UPDATE iw_runs r SET status='running', worker=$1,epoch=epoch+1,expires=clock_timestamp()+$2::bigint*interval '1 millisecond'
          FROM candidate c WHERE (r.tenant,r.run)=(c.tenant,c.run) RETURNING r.*")
            .bind(worker).bind(millis).fetch_optional(&mut *tx).await.map_err(storage)?;
        if let Some(row) = &row {
            crate::live::clear(&mut tx, &row.tenant, &row.run).await?;
        }
        tx.commit().await.map_err(storage)?;
        Ok(row.map(|r| Lease::new(self.clone(), r, worker)))
    }
}
pub(crate) fn lease_ms(duration: Duration) -> StoreResult<i64> {
    i64::try_from(duration.as_millis())
        .ok()
        .filter(|ms| *ms > 0 && *ms <= 86_400_000)
        .ok_or_else(|| RecoveryError::Invalid("lease duration must be 1 ms to 24 hours".into()))
}
