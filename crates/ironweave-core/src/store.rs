//! Application memory stored explicitly under a tenant and subject.
use serde_json::Value;
use std::{
    collections::BTreeMap,
    error::Error,
    future::Future,
    pin::Pin,
    sync::{Arc, RwLock},
};

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct TenantId(String);
impl TenantId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct SubjectId(String);
impl SubjectId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Host-selected ownership for facts shared across conversations.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct MemoryNamespace {
    pub tenant: TenantId,
    pub subject: SubjectId,
}
impl MemoryNamespace {
    pub fn new(tenant: TenantId, subject: SubjectId) -> Self {
        Self { tenant, subject }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("memory storage failed: {0}")]
    Storage(#[source] Box<dyn Error + Send + Sync>),
}

pub type MemoryFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, MemoryError>> + Send + 'a>>;

/// Key/value storage independent of any checkpoint. Each put atomically replaces
/// a single key in its namespace. A missing key and a stored JSON null are distinct.
///
/// ```
/// use ironweave_core::{MemoryHandle, MemoryNamespace, MemoryStore};
/// use std::sync::Arc;
/// async fn preferred_language(store: Arc<dyn MemoryStore>, scope: MemoryNamespace)
///     -> Result<Option<serde_json::Value>, ironweave_core::MemoryError> {
///     MemoryHandle::new(scope, store).get("language").await
/// }
/// ```
pub trait MemoryStore: Send + Sync {
    fn get<'a>(
        &'a self,
        namespace: &'a MemoryNamespace,
        key: &'a str,
    ) -> MemoryFuture<'a, Option<Value>>;
    fn put<'a>(
        &'a self,
        namespace: &'a MemoryNamespace,
        key: &'a str,
        value: &'a Value,
    ) -> MemoryFuture<'a, ()>;
}

/// A host can give a tool or graph node access to one subject's facts.
#[derive(Clone)]
pub struct MemoryHandle {
    namespace: MemoryNamespace,
    store: Arc<dyn MemoryStore>,
}
impl MemoryHandle {
    pub fn new(namespace: MemoryNamespace, store: Arc<dyn MemoryStore>) -> Self {
        Self { namespace, store }
    }
    pub async fn get(&self, key: &str) -> Result<Option<Value>, MemoryError> {
        self.store.get(&self.namespace, key).await
    }
    pub async fn put(&self, key: &str, value: &Value) -> Result<(), MemoryError> {
        self.store.put(&self.namespace, key, value).await
    }
}

#[derive(Default)]
pub struct InMemoryStore(RwLock<BTreeMap<MemoryNamespace, BTreeMap<String, Value>>>);
impl MemoryStore for InMemoryStore {
    fn get<'a>(
        &'a self,
        namespace: &'a MemoryNamespace,
        key: &'a str,
    ) -> MemoryFuture<'a, Option<Value>> {
        Box::pin(async move {
            let entries = self
                .0
                .read()
                .map_err(|_| MemoryError::Storage("memory lock poisoned".into()))?;
            Ok(entries
                .get(namespace)
                .and_then(|items| items.get(key))
                .cloned())
        })
    }
    fn put<'a>(
        &'a self,
        namespace: &'a MemoryNamespace,
        key: &'a str,
        value: &'a Value,
    ) -> MemoryFuture<'a, ()> {
        Box::pin(async move {
            let mut entries = self
                .0
                .write()
                .map_err(|_| MemoryError::Storage("memory lock poisoned".into()))?;
            entries
                .entry(namespace.clone())
                .or_default()
                .insert(key.to_owned(), value.clone());
            Ok(())
        })
    }
}
