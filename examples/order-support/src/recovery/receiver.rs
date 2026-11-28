//! Independent order service fixture. Its ledger never shares a transaction with a checkpoint.
//! Pre-key follow-ups retain their row IDs and a NULL operation key. When an older
//! checkpoint has a pending follow-up and such rows exist, delivery pauses for
//! reconciliation. If an operator identifies the accepted row independently, it
//! can be assigned the JSON key [tenant, thread, run, "follow_up"] before resume.
use ironweave_runtime::{EffectReceiver, Intent, ReceiverReply, RecoveryError, StoreResult};
use serde_json::{Value, json};
use sqlx::{
    Executor, SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::path::Path;

#[derive(Clone)]
pub struct OrderReceiver {
    pool: SqlitePool,
    keyed: bool,
}
fn storage(error: sqlx::Error) -> RecoveryError {
    RecoveryError::Storage(Box::new(error))
}
pub fn validate(args: &Value) -> StoreResult<Value> {
    let note = args
        .get("note")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 160);
    if args.get("order") != Some(&json!("A-104"))
        || args.as_object().is_none_or(|a| a.len() != 2)
        || note.is_none()
    {
        return Err(RecoveryError::Invalid(
            "expected A-104 and a delivery note of 1–160 characters".into(),
        ));
    }
    Ok(json!({"order":"A-104","note":note}))
}
impl OrderReceiver {
    pub async fn open(path: impl AsRef<Path>, keyed: bool) -> StoreResult<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(path)
                    .create_if_missing(true),
            )
            .await
            .map_err(storage)?;
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(storage)?;
        tx.execute(sqlx::raw_sql("CREATE TABLE IF NOT EXISTS orders (id TEXT PRIMARY KEY, version INTEGER NOT NULL,note TEXT);
            INSERT OR IGNORE INTO orders VALUES ('A-104',1,NULL);
            CREATE TABLE IF NOT EXISTS attempts (operation_key TEXT);
            CREATE TABLE IF NOT EXISTS mutations (version INTEGER PRIMARY KEY,operation_key TEXT UNIQUE,note TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS reads (id INTEGER PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS followups (id INTEGER PRIMARY KEY, operation_key TEXT);")).await.map_err(storage)?;
        let has_key: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('followups') WHERE name='operation_key')"
        ).fetch_one(&mut *tx).await.map_err(storage)?;
        if !has_key {
            sqlx::query("ALTER TABLE followups ADD COLUMN operation_key TEXT")
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
        }
        sqlx::query(
            "CREATE UNIQUE INDEX IF NOT EXISTS followups_by_operation ON followups(operation_key)",
        )
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(Self { pool, keyed })
    }
    pub async fn lookup(&self) -> StoreResult<Value> {
        sqlx::query("INSERT INTO reads DEFAULT VALUES")
            .execute(&self.pool)
            .await
            .map_err(storage)?;
        Ok(json!({"id":"A-104","status":"processing","version":self.version().await?}))
    }
    pub async fn version(&self) -> StoreResult<u64> {
        let n: i64 = sqlx::query_scalar("SELECT version FROM orders WHERE id='A-104'")
            .fetch_one(&self.pool)
            .await
            .map_err(storage)?;
        u64::try_from(n).map_err(|e| RecoveryError::Storage(Box::new(e)))
    }
    pub(super) async fn follow_up(&self, key: &str, scheduled_with_key: bool) -> StoreResult<()> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        if !scheduled_with_key {
            // Anonymous historical deliveries cannot be correlated with a pending legacy node.
            let ambiguous: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM followups WHERE operation_key IS NULL)
                 AND NOT EXISTS(SELECT 1 FROM followups WHERE operation_key=?)",
            )
            .bind(key)
            .fetch_one(&mut *tx)
            .await
            .map_err(storage)?;
            if ambiguous {
                return Err(RecoveryError::Receiver(
                    "pending legacy follow-up requires reconciliation with anonymous deliveries"
                        .into(),
                ));
            }
        }
        sqlx::query(
            "INSERT INTO followups(operation_key) VALUES (?) ON CONFLICT(operation_key) DO NOTHING",
        )
        .bind(key)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(())
    }
    pub async fn audit(&self) -> StoreResult<Ledger> {
        let (mutations,followups,reads):(i64,i64,i64)=sqlx::query_as("SELECT (SELECT COUNT(*) FROM mutations),(SELECT COUNT(*) FROM followups),(SELECT COUNT(*) FROM reads)").fetch_one(&self.pool).await.map_err(storage)?;
        let keys = sqlx::query_scalar("SELECT operation_key FROM attempts ORDER BY rowid")
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        let notes = sqlx::query_scalar("SELECT note FROM mutations ORDER BY version")
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        Ok(Ledger {
            mutations,
            followups,
            reads,
            keys,
            notes,
        })
    }
}
#[derive(Debug)]
pub struct Ledger {
    pub mutations: i64,
    pub followups: i64,
    pub reads: i64,
    pub keys: Vec<Option<String>>,
    pub notes: Vec<String>,
}
impl EffectReceiver for OrderReceiver {
    fn keyed(&self) -> bool {
        self.keyed
    }
    async fn dispatch(&self, intent: &Intent) -> StoreResult<ReceiverReply> {
        if intent.call.tool != "change_delivery_note" {
            return Err(RecoveryError::Invalid("unknown order tool".into()));
        }
        let args = validate(&intent.call.arguments)?;
        let key = self.keyed.then_some(&intent.operation_key);
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        sqlx::query("INSERT INTO attempts VALUES (?)")
            .bind(key)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        let seen: Option<i64> =
            sqlx::query_scalar("SELECT version FROM mutations WHERE operation_key=?")
                .bind(key)
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?;
        if let Some(version) = seen {
            tx.commit().await.map_err(storage)?;
            return Ok(ReceiverReply::Accepted(json!({"version":version})));
        }
        let version: i64 = sqlx::query_scalar("SELECT version FROM orders WHERE id='A-104'")
            .fetch_one(&mut *tx)
            .await
            .map_err(storage)?;
        let observed = u64::try_from(version).map_err(|e| RecoveryError::Storage(Box::new(e)))?;
        if Some(observed) != intent.call.resource_version {
            tx.commit().await.map_err(storage)?;
            return Ok(ReceiverReply::VersionChanged(observed));
        }
        let note = args["note"].as_str();
        sqlx::query("UPDATE orders SET version=version+1,note=? WHERE id='A-104'")
            .bind(note)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        sqlx::query("INSERT INTO mutations VALUES (?,?,?)")
            .bind(version + 1)
            .bind(key)
            .bind(note)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(ReceiverReply::Accepted(json!({"version":version+1})))
    }
    async fn receipt(&self, key: &str) -> StoreResult<Option<Value>> {
        if !self.keyed {
            return Err(RecoveryError::Receiver(
                "receiver has no receipt lookup".into(),
            ));
        }
        let version: Option<i64> =
            sqlx::query_scalar("SELECT version FROM mutations WHERE operation_key=?")
                .bind(key)
                .fetch_optional(&self.pool)
                .await
                .map_err(storage)?;
        Ok(version.map(|v| json!({"version":v})))
    }
}
