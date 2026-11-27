use crate::{
    OpenAiResponses, request,
    response::{Response, invalid, string},
};
use ironweave_core::{ModelError, ModelEvent, ModelRequest, ModelStream};
use ironweave_sse::{Frame, Frames};
use serde_json::Value;
use std::collections::HashMap;

pub(crate) fn open<'a>(
    adapter: &'a OpenAiResponses,
    request: &ModelRequest,
) -> Result<ModelStream<'a>, ModelError> {
    let body = request::encode(request, true)?;
    Ok(Box::pin(async_stream::try_stream! {
        let mut response = adapter.send(body,"text/event-stream").await?;
        let mut frames = Frames::default();
        let mut calls = FunctionCalls::default();
        while let Some(chunk) = response.chunk().await.map_err(|_|ModelError::Transport)? {
            for &byte in &chunk {
                if let Some(frame) = frames.push(byte)? {
                    if let Some(event) = calls.decode(frame)? {
                        let complete = matches!(event,ModelEvent::Completed(_));
                        yield event;
                        if complete {return;}
                    }
                }
            }
        }
        Err(invalid("stream ended before response completion"))?;
    }))
}

#[derive(Default)]
struct FunctionCalls(HashMap<usize, (String, String)>);

impl FunctionCalls {
    fn decode(&mut self, frame: Frame) -> Result<Option<ModelEvent>, ModelError> {
        let value: Value =
            serde_json::from_slice(&frame.data).map_err(|_| invalid("malformed SSE event JSON"))?;
        let kind = string(&value, "type")?;
        if !frame.event.is_empty() && frame.event != kind {
            return Err(invalid("SSE event type mismatch"));
        }
        let index = |key: &str| {
            value[key]
                .as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .ok_or_else(|| invalid("missing or invalid event index"))
        };
        let event = match kind {
            "response.output_item.added" => {
                let item = &value["item"];
                let output_index = index("output_index")?;
                if string(item, "type")? == "function_call" {
                    if self.0.len() >= 4096 {
                        return Err(invalid("too many streamed function calls"));
                    }
                    let ids = (
                        string(item, "id")?.to_owned(),
                        string(item, "call_id")?.to_owned(),
                    );
                    if self.0.insert(output_index, ids).is_some() {
                        return Err(invalid("duplicate function call index"));
                    }
                }
                return Ok(None);
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                string(&value, "item_id")?;
                let output_index = index("output_index")?;
                let content_index = index("content_index")?;
                let delta = string(&value, "delta")?.to_owned();
                if kind == "response.refusal.delta" {
                    ModelEvent::RefusalDelta {
                        output_index,
                        content_index,
                        delta,
                    }
                } else {
                    ModelEvent::TextDelta {
                        output_index,
                        content_index,
                        delta,
                    }
                }
            }
            "response.function_call_arguments.delta" => {
                let output_index = index("output_index")?;
                let item_id = string(&value, "item_id")?;
                let (_, call_id) = self
                    .0
                    .get(&output_index)
                    .filter(|(id, _)| id == item_id)
                    .ok_or_else(|| invalid("unknown function call item"))?;
                ModelEvent::ToolArgumentsDelta {
                    output_index,
                    call_id: call_id.clone(),
                    delta: string(&value, "delta")?.to_owned(),
                }
            }
            "response.completed" => {
                for (&index, (item_id, call_id)) in &self.0 {
                    let item = &value["response"]["output"][index];
                    if item["type"] != "function_call"
                        || item["id"].as_str() != Some(item_id)
                        || item["call_id"].as_str() != Some(call_id)
                    {
                        return Err(invalid("completed response changed function call identity"));
                    }
                }
                let response: Response = serde_json::from_value(value["response"].clone())
                    .map_err(|_| invalid("malformed completion"))?;
                ModelEvent::Completed(response.finish()?)
            }
            "response.failed" | "response.incomplete" | "error" => {
                return Err(
                    if value["code"] == "rate_limit_exceeded"
                        || value["response"]["error"]["code"] == "rate_limit_exceeded"
                    {
                        ModelError::RateLimited
                    } else {
                        ModelError::ProviderFailed
                    },
                );
            }
            // Item-done events are provisional. Only response.completed authorizes a final result.
            kind if kind.starts_with("response.") => return Ok(None),
            _ => return Err(invalid("unexpected SSE event type")),
        };
        Ok(Some(event))
    }
}
