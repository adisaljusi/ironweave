use crate::PgStore;
use ironweave_core::{MemoryError, MemoryFuture, MemoryNamespace, MemoryStore};
use serde_json::Value;
use sqlx::types::Json;
use std::error::Error;
fn storage(error: impl Error + Send + Sync + 'static) -> MemoryError {
    MemoryError::Storage(Box::new(error))
}

impl MemoryStore for PgStore {
    fn get<'a>(
        &'a self,
        namespace: &'a MemoryNamespace,
        key: &'a str,
    ) -> MemoryFuture<'a, Option<Value>> {
        Box::pin(async move {
            let row: Option<Json<Value>> = sqlx::query_scalar(
                "SELECT value FROM iw_memory WHERE tenant=$1 AND subject=$2 AND key=$3",
            )
            .bind(namespace.tenant.as_str())
            .bind(namespace.subject.as_str())
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
            Ok(row.map(|Json(value)| value))
        })
    }

    fn put<'a>(
        &'a self,
        namespace: &'a MemoryNamespace,
        key: &'a str,
        value: &'a Value,
    ) -> MemoryFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("INSERT INTO iw_memory (tenant, subject, key, value) VALUES ($1, $2, $3, $4) ON CONFLICT (tenant, subject, key) DO UPDATE SET value=excluded.value")
                .bind(namespace.tenant.as_str())
                .bind(namespace.subject.as_str())
                .bind(key)
                .bind(Json(value))
                .execute(&self.pool)
                .await.map_err(storage)?;
            Ok(())
        })
    }
}
