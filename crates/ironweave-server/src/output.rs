//! Live text subscriptions start at the current relay head and never advance journal cursors.
use crate::{Api, ApiError, SharedService, Tenant};
use axum::{
    Extension,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use ironweave_postgres::{LiveFrame, RunStatus};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LiveQuery {}

pub(super) async fn output(
    State(service): State<SharedService>,
    Extension(tenant): Extension<Tenant>,
    Path(run): Path<String>,
    Query(_query): Query<LiveQuery>,
    headers: HeaderMap,
) -> Api<Response> {
    if headers.contains_key("last-event-id") {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            json!({"error":"invalid_cursor"}),
        ));
    }
    // Capture head and validate ownership before returning the Ready acknowledgment or SSE headers.
    let mut head = service.store.live_head(&tenant.0, &run).await?;
    let stream = async_stream::stream! {
        yield Ok(event(json!({"kind": "ready", "run": run, "epoch": head.epoch})));
        while !matches!(head.status, RunStatus::Completed | RunStatus::Failed | RunStatus::Cancelled) {
            let batch = match service.store.live_after(&tenant.0, &run, head.epoch, head.sequence).await {
                Ok(batch) => batch,
                Err(error) => {
                    yield Err(error);
                    break;
                }
            };
            let discarded = head.status != batch.head.status && matches!(batch.head.status,
                RunStatus::Paused | RunStatus::Completed | RunStatus::Failed | RunStatus::Cancelled);
            head = batch.head;
            if batch.gap || discarded {
                yield Ok(event(json!({"kind": "gap", "run": run, "epoch": head.epoch})));
            }
            for frame in batch.frames {
                let data = match frame {
                    LiveFrame::Text { attempt, output_index, content_index, delta } => json!({
                        "kind": "text", "run": run, "epoch": head.epoch, "attempt": attempt,
                        "output_index": output_index, "content_index": content_index, "delta": delta
                    }),
                    LiveFrame::Gap => json!({"kind": "gap", "run": run, "epoch": head.epoch}),
                };
                yield Ok(event(data));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

fn event(payload: Value) -> Event {
    Event::default().event("output").data(payload.to_string())
}
