//! Authenticated HTTP serving and independent PostgreSQL graph workers.
mod api;
mod events;
mod output;
pub mod registry;
pub mod studio;
pub mod worker;
pub mod workload;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use ironweave_postgres::PgStore;
use ironweave_runtime::RecoveryError;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

/// Called for each /v1 request. A host can resolve opaque bearer credentials itself.
pub type Resolver = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
pub fn static_credentials(tokens: BTreeMap<String, String>) -> Result<Resolver, &'static str> {
    if tokens.is_empty()
        || tokens.iter().any(|(k, v)| {
            k.trim().is_empty()
                || k.bytes().any(|c| c.is_ascii_whitespace())
                || v.is_empty()
                || v.len() > 100
        })
    {
        return Err("invalid credential configuration");
    }
    Ok(Arc::new(move |token| tokens.get(token).cloned()))
}
#[derive(Clone)]
pub struct Service {
    pub store: PgStore,
    pub resolver: Resolver,
    pub workload: Arc<dyn workload::Workload>,
    pub event_window: std::num::NonZeroU32,
}
#[derive(Clone)]
pub struct Tenant(pub String);
/// Add host-owned routes to the same authenticated namespace. Handlers receive `Extension<Tenant>`.
pub fn router(service: Service, extensions: Router<Service>) -> Router {
    let extensions = extensions.with_state(service.clone());
    shared_router(
        SharedService {
            store: service.store,
            resolver: service.resolver,
            hosts: Hosts::Legacy(service.workload),
            event_window: service.event_window,
        },
        extensions,
    )
}

#[derive(Clone)]
enum Hosts {
    Legacy(Arc<dyn workload::Workload>),
    Registered(Arc<registry::Registry>),
}
impl Hosts {
    fn default_workload(&self) -> Result<&dyn workload::Workload, RecoveryError> {
        match self {
            Self::Legacy(w) => Ok(w.as_ref()),
            Self::Registered(reg) => reg.default.as_deref().ok_or(RecoveryError::Incompatible),
        }
    }
}
#[derive(Clone)]
struct SharedService {
    store: PgStore,
    resolver: Resolver,
    hosts: Hosts,
    event_window: std::num::NonZeroU32,
}

/// Serve registered agent definitions and the registry's optional default workload.
pub fn registered_router(
    store: PgStore,
    resolver: Resolver,
    registry: Arc<registry::Registry>,
    event_window: std::num::NonZeroU32,
) -> Router {
    shared_router(
        SharedService {
            store,
            resolver,
            hosts: Hosts::Registered(registry),
            event_window,
        },
        Router::new(),
    )
}

fn shared_router(service: SharedService, extensions: Router<SharedService>) -> Router {
    let api = Router::new()
        .route("/threads", get(api::threads).post(api::create))
        .route("/threads/{thread}", get(api::thread))
        .route("/threads/{thread}/runs", get(api::runs).post(api::submit))
        .route(
            "/threads/{thread}/memory/{key}",
            get(api::memory).put(api::put_memory),
        )
        .route("/runs/{run}", get(api::run))
        .route("/runs/{run}/checkpoint", get(api::checkpoint))
        .route("/runs/{run}/snapshot", get(events::snapshot))
        .route("/runs/{run}/events", get(events::events))
        .route("/runs/{run}/output", get(output::output))
        .route("/runs/{run}/trace", get(api::trace))
        .route("/runs/{run}/graph", get(api::graph))
        .route("/runs/{run}/cancel", post(api::cancel))
        .route(
            "/runs/{run}/interrupts/{interrupt}/response",
            post(api::decide),
        )
        .merge(extensions)
        .route_layer(middleware::from_fn_with_state(service.clone(), auth));
    Router::new()
        .nest("/v1", api)
        .route("/health", get(|| async { StatusCode::OK }))
        .route("/ready", get(ready))
        .with_state(service)
}
async fn ready(State(s): State<SharedService>) -> StatusCode {
    if s.store.ready().await.is_ok() {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}
async fn auth(State(s): State<SharedService>, mut req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"));
    let Some(tenant) = token.and_then(|(_, token)| (s.resolver)(token)) else {
        return ApiError(StatusCode::UNAUTHORIZED, json!({"error":"unauthorized"})).into_response();
    };
    req.extensions_mut().insert(Tenant(tenant));
    let mut result = next.run(req).await;
    result.headers_mut().insert(
        "cache-control",
        axum::http::HeaderValue::from_static("no-store"),
    );
    result
}
struct ApiError(StatusCode, Value);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}
impl From<RecoveryError> for ApiError {
    fn from(e: RecoveryError) -> Self {
        let (code, msg) = match e {
            RecoveryError::Missing => (StatusCode::NOT_FOUND, "not_found"),
            RecoveryError::Invalid(_) => (StatusCode::BAD_REQUEST, "invalid_request"),
            RecoveryError::Incompatible => (StatusCode::CONFLICT, "incompatible_definition"),
            RecoveryError::Conflict => (StatusCode::CONFLICT, "conflict"),
            RecoveryError::Storage(_) | RecoveryError::Receiver(_) | RecoveryError::Format(_) => {
                (StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
            }
        };
        Self(code, json!({"error":msg}))
    }
}
type Api<T> = Result<T, ApiError>;
