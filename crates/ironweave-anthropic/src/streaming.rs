use crate::{
    AnthropicMessages, BUFFER_LIMIT, request,
    response::{finish, invalid, string},
};
use ironweave_core::{ModelError, ModelEvent, ModelRequest, ModelStream};
use ironweave_sse::{Frame, Frames};
use serde_json::{Value, json};

pub(crate) fn open<'a>(
    adapter: &'a AnthropicMessages,
    request: &ModelRequest,
) -> Result<ModelStream<'a>, ModelError> {
    let body = request::encode(request, true)?;
    Ok(Box::pin(async_stream::try_stream! {
        let mut reply = adapter.send(body, "text/event-stream").await?;
        let mut frames = Frames::default();
        let mut state = MessageStream::default();
        while let Some(chunk) = reply.chunk().await.map_err(|_| ModelError::Transport)? {
            for &byte in &chunk {
                if let Some(frame) = frames.push(byte)? {
                    if let Some(event) = state.accept(frame)? {
                        let done = matches!(event, ModelEvent::Completed(_));
                        yield event;
                        if done {
                            return;
                        }
                    }
                }
            }
        }
        Err(invalid("stream ended before message_stop"))?;
    }))
}

#[derive(Default)]
struct MessageStream {
    message: Option<Value>,
    blocks: Vec<Block>,
    received_delta: bool,
    bytes: usize,
}
struct Block {
    wire: Value,
    arguments: String,
    closed: bool,
}
impl Block {
    fn delta(&mut self, index: usize, delta: &Value) -> Result<Option<ModelEvent>, ModelError> {
        let kind = string(&self.wire, "type")?;
        let event = match (kind, string(delta, "type")?) {
            ("text", "text_delta") => {
                let piece = string(delta, "text")?;
                append(&mut self.wire, "text", piece)?;
                Some(ModelEvent::TextDelta {
                    output_index: index,
                    content_index: 0,
                    delta: piece.into(),
                })
            }
            ("tool_use" | "server_tool_use", "input_json_delta") => {
                let piece = string(delta, "partial_json")?;
                self.arguments.push_str(piece);
                if kind == "tool_use" {
                    Some(ModelEvent::ToolArgumentsDelta {
                        output_index: index,
                        call_id: string(&self.wire, "id")?.into(),
                        delta: piece.into(),
                    })
                } else {
                    None
                }
            }
            ("thinking", "thinking_delta") => {
                append(&mut self.wire, "thinking", string(delta, "thinking")?)?;
                None
            }
            ("thinking", "signature_delta") => {
                append(&mut self.wire, "signature", string(delta, "signature")?)?;
                None
            }
            ("text", "citations_delta") => {
                let citation = delta
                    .get("citation")
                    .filter(|v| v.is_object())
                    .ok_or_else(|| invalid("invalid citation"))?;
                if self.wire["citations"].is_null() {
                    self.wire["citations"] = json!([]);
                }
                self.wire["citations"]
                    .as_array_mut()
                    .ok_or_else(|| invalid("invalid citations"))?
                    .push(citation.clone());
                None
            }
            _ => return Err(invalid("unexpected delta for content block")),
        };
        Ok(event)
    }
    fn close(&mut self) -> Result<(), ModelError> {
        if !self.arguments.is_empty() {
            let parsed: Value = serde_json::from_str(&self.arguments)
                .map_err(|_| invalid("malformed tool input JSON"))?;
            if !parsed.is_object() {
                return Err(invalid("tool input must be an object"));
            }
            self.wire["input"] = parsed;
        }
        self.closed = true;
        Ok(())
    }
}
fn append(block: &mut Value, field: &str, piece: &str) -> Result<(), ModelError> {
    let Value::String(s) = &mut block[field] else {
        return Err(invalid("invalid content field"));
    };
    s.push_str(piece);
    Ok(())
}
impl MessageStream {
    fn accept(&mut self, frame: Frame) -> Result<Option<ModelEvent>, ModelError> {
        self.bytes = self.bytes.saturating_add(frame.data.len());
        if self.bytes > BUFFER_LIMIT {
            return Err(invalid("streamed response exceeds buffer limit"));
        }
        let mut v: Value =
            serde_json::from_slice(&frame.data).map_err(|_| invalid("malformed SSE event JSON"))?;
        let kind = string(&v, "type")?;
        if !frame.event.is_empty() && frame.event != kind {
            return Err(invalid("SSE event type mismatch"));
        }
        let index = || {
            v["index"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| invalid("invalid block index"))
        };
        match kind {
            "ping" => (),
            "error" => {
                return Err(if v["error"]["type"] == "rate_limit_error" {
                    ModelError::RateLimited
                } else {
                    ModelError::ProviderFailed
                });
            }
            "message_start" => {
                if self.message.is_some()
                    || v["message"]["type"] != "message"
                    || !v["message"]["content"]
                        .as_array()
                        .is_some_and(Vec::is_empty)
                {
                    return Err(invalid("unexpected message_start"));
                }
                self.message = Some(v["message"].take());
            }
            "content_block_start" => {
                if self.message.is_none() || self.received_delta || index()? != self.blocks.len() {
                    return Err(invalid("unexpected content_block_start"));
                }
                string(&v["content_block"], "type")?;
                self.blocks.push(Block {
                    wire: v["content_block"].take(),
                    arguments: String::new(),
                    closed: false,
                });
            }
            "content_block_delta" | "content_block_stop" => {
                let index = index()?;
                let block = self
                    .blocks
                    .get_mut(index)
                    .filter(|b| !b.closed)
                    .ok_or_else(|| invalid("unknown or closed content block"))?;
                if kind == "content_block_stop" {
                    block.close()?;
                } else {
                    return block.delta(index, &v["delta"]);
                }
            }
            "message_delta" => {
                if self.blocks.iter().any(|b| !b.closed) {
                    return Err(invalid("message ended with an incomplete content block"));
                }
                let msg = self
                    .message
                    .as_mut()
                    .ok_or_else(|| invalid("missing message_start"))?;
                let delta = v["delta"]
                    .as_object()
                    .ok_or_else(|| invalid("invalid message_delta"))?;
                for (key, value) in delta {
                    if matches!(
                        key.as_str(),
                        "model" | "id" | "type" | "role" | "content" | "usage"
                    ) {
                        return Err(invalid("message_delta changes message identity or content"));
                    }
                    msg[key] = value.clone();
                }
                if let Some(usage) = v.get("usage") {
                    let fields = usage
                        .as_object()
                        .ok_or_else(|| invalid("invalid stream usage"))?;
                    let dst = msg["usage"]
                        .as_object_mut()
                        .ok_or_else(|| invalid("invalid initial usage"))?;
                    dst.extend(fields.clone());
                }
                self.received_delta = true;
            }
            "message_stop" => {
                if !self.received_delta {
                    return Err(invalid("missing message_delta"));
                }
                let mut msg = self
                    .message
                    .take()
                    .ok_or_else(|| invalid("missing message_start"))?;
                msg["content"] = Value::Array(self.blocks.drain(..).map(|b| b.wire).collect());
                return Ok(Some(ModelEvent::Completed(finish(msg)?)));
            }
            _ => (), // Anthropic may add new event names independently of the message lifecycle.
        }
        Ok(None)
    }
}
