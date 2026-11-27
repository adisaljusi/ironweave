use std::{error::Error, path::Path};

use ironweave_core::{MemoryError, MemoryFuture, MemoryNamespace, MemoryStore};
use ironweave_runtime::StoreResult;
use serde_json::Value;
use sqlx::SqlitePool;

#[derive(Clone)]
pub struct SqliteMemoryStore {
    pool: SqlitePool,
}

impl SqliteMemoryStore {
    /// Open a persistent memory store. The file may also hold thread checkpoints.
    pub async fn open(path: impl AsRef<Path>) -> StoreResult<Self> {
        Ok(Self {
            pool: super::open_pool(path).await?,
        })
    }
}

fn storage(error: impl Error + Send + Sync + 'static) -> MemoryError {
    MemoryError::Storage(Box::new(error))
}

impl MemoryStore for SqliteMemoryStore {
    fn get<'a>(
        &'a self,
        namespace: &'a MemoryNamespace,
        key: &'a str,
    ) -> MemoryFuture<'a, Option<Value>> {
        Box::pin(async move {
            let row: Option<String> = sqlx::query_scalar(
                "SELECT value FROM memory WHERE tenant=? AND subject=? AND key=?",
            )
            .bind(namespace.tenant.as_str())
            .bind(namespace.subject.as_str())
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
            row.map(|value| serde_json::from_str(&value))
                .transpose()
                .map_err(storage)
        })
    }

    fn put<'a>(
        &'a self,
        namespace: &'a MemoryNamespace,
        key: &'a str,
        value: &'a Value,
    ) -> MemoryFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("INSERT INTO memory (tenant, subject, key, value) VALUES (?, ?, ?, ?) ON CONFLICT (tenant, subject, key) DO UPDATE SET value=excluded.value")
                .bind(namespace.tenant.as_str())
                .bind(namespace.subject.as_str())
                .bind(key)
                .bind(serde_json::to_string(value).map_err(storage)?)
                .execute(&self.pool)
                .await.map_err(storage)?;
            Ok(())
        })
    }
}
