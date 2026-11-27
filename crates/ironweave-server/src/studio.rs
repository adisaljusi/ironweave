//! Same-origin browser assets and a tenant-scoped experiment archive reader.
use crate::{ApiError, Service, Tenant};
use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use ironweave_eval::{Archive, Comparison, EvalError};
use serde::Deserialize;
use serde_json::json;
use std::{io::ErrorKind, path::PathBuf};

/// Public static document and modules. All run data stays behind authenticated v1 routes.
pub fn assets() -> Router {
    Router::new()
        .route("/studio", get(page))
        .route("/studio/studio.css", get(styles))
        .route("/studio/studio.js", get(script))
}

async fn page() -> impl IntoResponse {
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CACHE_CONTROL, "no-store"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; connect-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'",
        ),
    ];
    (headers, include_str!("../../../studio/index.html"))
}

async fn styles() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css")],
        include_str!("../../../studio/studio.css"),
    )
}

async fn script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript")],
        include_str!("../../../studio/studio.js"),
    )
}

/// Merge these routes into the authenticated v1 namespace using `router`.
pub fn comparisons(archive: PathBuf) -> Router<Service> {
    Router::new()
        .route("/experiments/compare", get(compare))
        .with_state(archive)
}

#[derive(Deserialize)]
struct Pair {
    baseline: String,
    candidate: String,
}

async fn compare(
    Extension(tenant): Extension<Tenant>,
    State(path): State<PathBuf>,
    Query(pair): Query<Pair>,
) -> Result<Json<Vec<Comparison>>, ApiError> {
    let rows = tokio::task::spawn_blocking(move || {
        Archive::new(path).compare(&tenant.0, &pair.baseline, &pair.candidate)
    })
    .await
    .map_err(|_| internal())?
    .map_err(|error| match error {
        EvalError::Io(e) if e.kind() == ErrorKind::NotFound => {
            ApiError(StatusCode::NOT_FOUND, json!({"error":"not_found"}))
        }
        EvalError::Incompatible => ApiError(
            StatusCode::CONFLICT,
            json!({"error":"incompatible_experiments"}),
        ),
        EvalError::Invalid("identifier") => {
            ApiError(StatusCode::BAD_REQUEST, json!({"error":"invalid_request"}))
        }
        _ => internal(),
    })?;
    Ok(Json(rows))
}

fn internal() -> ApiError {
    ApiError(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({"error":"internal_error"}),
    )
}
