use futures_util::stream;
use ironweave::{agent::*, *};
use serde_json::Value;
use std::sync::Mutex;

pub(super) struct Fixture {
    caps: ModelCapabilities,
    pub(super) requests: Mutex<Vec<ModelRequest>>,
    first: Vec<ModelEvent>,
    pub(super) repeat: bool,
    pub(super) finish: Option<std::sync::Arc<tokio::sync::Notify>>,
}
pub(super) fn request() -> ModelRequest {
    ModelRequest {
        model: ModelId::from_config(Some("orders")).unwrap(),
        messages: vec![Message::user("status?")],
        options: Default::default(),
    }
}
pub(super) fn response(content: Vec<ContentBlock>) -> ModelResponse {
    ModelResponse {
        model: request().model,
        content,
        usage: None,
        provider_metadata: Default::default(),
    }
}
pub(super) fn call(id: &str, name: &str, args: Value) -> ContentBlock {
    ContentBlock::ToolCall {
        call_id: id.into(),
        name: name.into(),
        arguments: args,
    }
}
pub(super) fn delta(index: usize, id: &str, delta: &str) -> ModelEvent {
    ModelEvent::ToolArgumentsDelta {
        output_index: index,
        call_id: id.into(),
        delta: delta.into(),
    }
}
impl Fixture {
    pub(super) fn new(first: Vec<ModelEvent>) -> Self {
        Self {
            caps: ModelCapabilities {
                streaming: true,
                tool_calling: true,
                input_kinds: vec![
                    ContentKind::Text,
                    ContentKind::ToolCall,
                    ContentKind::ToolResult,
                    ContentKind::HostedTool,
                ],
                structured_output: false,
            },
            first,
            requests: Mutex::default(),
            repeat: false,
            finish: None,
        }
    }
}
impl ModelAdapter for Fixture {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.caps)
    }
    fn generate<'a>(&'a self, _: &'a ModelRequest) -> ModelFuture<'a> {
        panic!("streaming model")
    }
    fn stream<'a>(&'a self, r: &'a ModelRequest) -> Result<ModelStream<'a>, ModelError> {
        let mut requests = self.requests.lock().unwrap();
        let events = if requests.is_empty() || self.repeat {
            self.first.clone()
        } else {
            vec![ModelEvent::Completed(response(vec![ContentBlock::text(
                "both found",
            )]))]
        };
        let gate = self.finish.clone().filter(|_| requests.is_empty());
        requests.push(r.clone());
        if let Some(gate) = gate {
            return Ok(Box::pin(async_stream::try_stream! {
                for event in events {
                    if matches!(event, ModelEvent::Completed(_)) { gate.notified().await; }
                    yield event;
                }
            }));
        }
        Ok(Box::pin(stream::iter(events.into_iter().map(Ok))))
    }
}
pub(super) fn config() -> AgentConfig {
    let mut cfg = AgentConfig::new(
        RunIdentity {
            thread: "t".into(),
            run: "r".into(),
            parent: None,
        },
        ToolContext::new("customer", ["lookup"]),
    );
    cfg.limits.concurrency = 2.try_into().unwrap();
    cfg
}
