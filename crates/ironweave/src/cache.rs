//! Opt-in, in-process caching for one fixed provider deployment.
//!
//! Construct a new cache when changing the endpoint, credentials, deployment revision or
//! another adapter setting. The host chooses the tenant and context before supplying a
//! scoped adapter to a direct caller or an agent. Request equality includes the selected model,
//! ordered messages and blocks, tools, native output schema and provider-specific options.
//! Refusals and failed responses pass through. When the corresponding schema support is
//! disabled, constrained outputs and tool calls are conservatively excluded from storage.
//! A stream hit yields one terminal completion with the original usage and provider metadata.
//! Dropping a stream releases its provider stream. An incomplete response is never stored.
//!
//! ```
//! use ironweave::{ModelAdapter, ModelError, TenantId, cache::{CachedModel, ModelCache}};
//! use std::{num::NonZeroUsize, sync::Arc};
//!
//! fn support_model(provider: Arc<dyn ModelAdapter>, tenant: TenantId) -> Result<CachedModel, ModelError> {
//!     let cache = ModelCache::new(provider, NonZeroUsize::MIN);
//!     cache.scoped(tenant, "order-support-v1")
//! }
//! ```

use crate::{
    ContentBlock, ModelAdapter, ModelCapabilities, ModelError, ModelEvent, ModelFuture, ModelId,
    ModelRequest, ModelResponse, ModelStream, ResponseAdmission, TenantId,
};
use futures_util::{TryStreamExt, stream::once};
use std::{
    collections::VecDeque,
    num::NonZeroUsize,
    sync::{Arc, Mutex, MutexGuard},
};

/// Cache observers receive only the outcome of each lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheEvent {
    Hit,
    Miss,
}

#[derive(Clone, PartialEq, Eq)]
struct Scope {
    tenant: TenantId,
    context: String,
}

struct Entry {
    scope: Scope,
    request: ModelRequest,
    response: Arc<ModelResponse>,
}

#[derive(Default)]
struct Entries {
    generation: Arc<()>,
    responses: VecDeque<Entry>,
}

impl Entries {
    fn response(&self, scope: &Scope, request: &ModelRequest) -> Option<&Arc<ModelResponse>> {
        self.responses
            .iter()
            .find(|entry| entry.scope == *scope && entry.request == *request)
            .map(|entry| &entry.response)
    }
}

enum Lookup {
    Hit(ModelResponse),
    Miss(Arc<()>),
}

struct Deployment {
    provider: Arc<dyn ModelAdapter>,
    capacity: NonZeroUsize,
    entries: Mutex<Entries>,
}

impl Deployment {
    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// An entry-bounded cache shared by the scopes of one provider deployment.
/// Concurrent misses may call the provider independently. The first completed response is
/// retained until eviction or invalidation. A caller with stricter acceptance criteria
/// can replace an ineligible response. Entries are evicted in insertion order.
#[derive(Clone)]
pub struct ModelCache(Arc<Deployment>);

impl ModelCache {
    /// Binds the lifetime of cached responses to this configured adapter.
    pub fn new(provider: Arc<dyn ModelAdapter>, capacity: NonZeroUsize) -> Self {
        Self(Arc::new(Deployment {
            provider,
            capacity,
            entries: Mutex::default(),
        }))
    }

    /// Invalidates every scope. Requests already in flight can complete, but their
    /// responses cannot repopulate the cleared cache.
    pub fn clear(&self) {
        *self.0.entries() = Entries::default();
    }

    /// Selects a host-owned privacy scope. Include any authorization or context revision
    /// that can change the answer the caller may receive.
    ///
    /// # Errors
    /// Returns a configuration error for an empty tenant or context.
    pub fn scoped(
        &self,
        tenant: TenantId,
        context: impl Into<String>,
    ) -> Result<CachedModel, ModelError> {
        let context = context.into();
        if tenant.as_str().trim().is_empty() || context.trim().is_empty() {
            return Err(ModelError::MissingConfiguration {
                field: "model cache scope",
            });
        }
        Ok(CachedModel {
            deployment: self.0.clone(),
            scope: Scope { tenant, context },
            observer: None,
        })
    }
}

/// A model adapter whose lookups are limited to one tenant and context.
#[derive(Clone)]
pub struct CachedModel {
    deployment: Arc<Deployment>,
    scope: Scope,
    observer: Option<Arc<dyn Fn(CacheEvent) + Send + Sync>>,
}

impl CachedModel {
    /// Observes lookups on this handle. Callbacks run outside the cache lock.
    #[must_use]
    pub fn with_observer(mut self, observer: impl Fn(CacheEvent) + Send + Sync + 'static) -> Self {
        self.observer = Some(Arc::new(observer));
        self
    }

    fn lookup(&self, request: &ModelRequest, admit: Option<&ResponseAdmission<'_>>) -> Lookup {
        let (generation, candidate) = {
            let entries = self.deployment.entries();
            (
                entries.generation.clone(),
                entries.response(&self.scope, request).cloned(),
            )
        };
        let result = match candidate {
            Some(response) if admit.is_none_or(|check| check(&response)) => {
                Lookup::Hit((*response).clone())
            }
            Some(rejected) => {
                self.deployment
                    .entries()
                    .responses
                    .retain(|entry| !Arc::ptr_eq(&entry.response, &rejected));
                Lookup::Miss(generation)
            }
            None => Lookup::Miss(generation),
        };
        if let Some(observer) = &self.observer {
            observer(match result {
                Lookup::Hit(_) => CacheEvent::Hit,
                Lookup::Miss(_) => CacheEvent::Miss,
            });
        }
        result
    }

    fn store(&self, generation: &Arc<()>, request: &ModelRequest, response: &ModelResponse) {
        let mut entries = self.deployment.entries();
        if !Arc::ptr_eq(&entries.generation, generation)
            || entries.response(&self.scope, request).is_some()
        {
            return;
        }
        if entries.responses.len() == self.deployment.capacity.get() {
            entries.responses.pop_front();
        }
        entries.responses.push_back(Entry {
            scope: self.scope.clone(),
            request: request.clone(),
            response: Arc::new(response.clone()),
        });
    }

    async fn fetch(
        &self,
        request: &ModelRequest,
        admit: Option<&ResponseAdmission<'_>>,
    ) -> Result<ModelResponse, ModelError> {
        let generation = match self.lookup(request, admit) {
            Lookup::Hit(response) => return Ok(response),
            Lookup::Miss(generation) => generation,
        };
        let provider = &self.deployment.provider;
        let response = match admit {
            Some(check) => provider.generate_with_admission(request, check).await?,
            None => provider.generate(request).await?,
        };
        let accepted = match admit {
            Some(check) => {
                !response
                    .content
                    .iter()
                    .any(|block| matches!(block, ContentBlock::Refusal(_)))
                    && check(&response)
            }
            None => cacheable(request, &response),
        };
        if accepted {
            self.store(&generation, request, &response);
        }
        Ok(response)
    }
}

fn cacheable(request: &ModelRequest, response: &ModelResponse) -> bool {
    if let Some(output) = &request.options.output_schema {
        #[cfg(feature = "structured")]
        return crate::structured::native_value(&response.content)
            .is_ok_and(|value| conforms(&output.schema, &value));
        #[cfg(not(feature = "structured"))]
        {
            let _ = output;
            return false;
        }
    }
    let mut call_ids = std::collections::BTreeSet::new();
    response.content.iter().all(|block| match block {
        ContentBlock::Refusal(_) => false,
        ContentBlock::ToolCall {
            call_id,
            name,
            arguments,
        } => {
            !call_id.trim().is_empty()
                && call_ids.insert(call_id)
                && request
                    .options
                    .tools
                    .iter()
                    .find(|tool| tool.name == *name)
                    .is_some_and(|tool| conforms(&tool.parameters, arguments))
        }
        ContentBlock::Text(_)
        | ContentBlock::Image { .. }
        | ContentBlock::ToolResult { .. }
        | ContentBlock::HostedTool { .. }
        | ContentBlock::ProviderExtension { .. } => true,
    })
}

#[cfg(any(feature = "structured", feature = "agent"))]
fn conforms(schema: &serde_json::Value, value: &serde_json::Value) -> bool {
    crate::SchemaValidator::new(schema).is_ok_and(|validator| validator.validate(value).is_ok())
}

#[cfg(not(any(feature = "structured", feature = "agent")))]
fn conforms(_: &serde_json::Value, _: &serde_json::Value) -> bool {
    false
}

impl ModelAdapter for CachedModel {
    fn capabilities(&self, model: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        self.deployment.provider.capabilities(model)
    }

    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(self.fetch(request, None))
    }

    fn generate_with_admission<'a>(
        &'a self,
        request: &'a ModelRequest,
        admit: &'a ResponseAdmission<'a>,
    ) -> ModelFuture<'a> {
        Box::pin(self.fetch(request, Some(admit)))
    }

    fn stream<'a>(&'a self, request: &'a ModelRequest) -> Result<ModelStream<'a>, ModelError> {
        let generation = match self.lookup(request, None) {
            Lookup::Hit(response) => {
                return Ok(Box::pin(once(async move {
                    Ok(ModelEvent::Completed(response))
                })));
            }
            Lookup::Miss(generation) => generation,
        };
        let mut events = self.deployment.provider.stream(request)?;
        Ok(Box::pin(async_stream::try_stream! {
            while let Some(event) = events.try_next().await? {
                if let ModelEvent::Completed(response) = &event {
                    if events.try_next().await?.is_some() {
                        Err(ModelError::InvalidResponse { reason: "event after stream completion" })?;
                    }
                    if cacheable(request, response) {
                        self.store(&generation, request, response);
                    }
                    yield event;
                    return;
                }
                yield event;
            }
            Err(ModelError::InvalidResponse { reason: "stream ended before completion" })?;
        }))
    }
}
