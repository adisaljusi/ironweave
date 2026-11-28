use crate::{Api, ApiError, SharedService as Service, Tenant, api::load};
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use ironweave_postgres::RunStatus;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Deserialize)]
pub(super) struct Cursor {
    after: Option<i64>,
}
pub(super) async fn snapshot(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(run): Path<String>,
) -> Api<Json<Value>> {
    let (row, cursor) = s.store.run_cursor(&t.0, &run).await?;
    Ok(Json(
        json!({"cursor":cursor,"status":row.status,"error":row.error,"pause_reason":row.pause_reason,"checkpoint":load(&s,&row,None).await?}),
    ))
}
pub(super) async fn events(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(run): Path<String>,
    Query(q): Query<Cursor>,
    headers: HeaderMap,
) -> Api<Response> {
    let (_, head) = s.store.run_cursor(&t.0, &run).await?;
    let invalid = || ApiError(StatusCode::BAD_REQUEST, json!({"error":"invalid_cursor"}));
    let last = headers
        .get("last-event-id")
        .map(|v| {
            v.to_str()
                .ok()
                .and_then(|s| s.parse::<i64>().ok())
                .ok_or_else(invalid)
        })
        .transpose()?;
    let mut after = last.or(q.after).unwrap_or(0);
    if after < 0 || after > head {
        return Err(invalid());
    }
    let window = i64::from(s.event_window.get());
    let resync = json!({"error":"cursor_expired","snapshot":format!("/v1/runs/{run}/snapshot")});
    if after < head - window {
        return Err(ApiError(StatusCode::GONE, resync));
    }
    let stream = async_stream::stream! {
        loop {
            let (row, head) = match s.store.run_cursor(&t.0, &run).await {
                Ok(position) => position,
                Err(error) => { yield Err(error); break; }
            };
            if after < head - window {
                yield Ok(Event::default().event("resync").data(resync.to_string()));
                break;
            }
            let batch = match s.store.events(&t.0, &run, after).await {
                Ok(events) => events,
                Err(error) => { yield Err(error); break; }
            };
            let exhausted = batch.len() < 256;
            for event in batch {
                after = event.cursor;
                yield Ok(Event::default().id(after.to_string()).data(json!(event).to_string()));
            }
            if after >= head && matches!(row.status, RunStatus::Completed | RunStatus::Failed | RunStatus::Cancelled) {
                break;
            }
            if exhausted {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}
