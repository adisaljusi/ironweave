use ironweave::{
    ContentBlock, ContentKind, Message, ModelAdapter, ModelCapabilities, ModelError, ModelFuture,
    ModelId, ModelRequest, ModelResponse,
};
use serde_json::Value;
use std::{collections::VecDeque, sync::Mutex};

pub(super) fn request() -> ModelRequest {
    ModelRequest {
        model: ModelId::from_config(Some("orders")).unwrap(),
        messages: vec![Message::user("Return the order record.")],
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

pub(super) struct Conversation {
    pub(super) caps: ModelCapabilities,
    responses: Mutex<VecDeque<Result<ModelResponse, ModelError>>>,
    pub(super) requests: Mutex<Vec<ModelRequest>>,
}

impl Conversation {
    pub(super) fn tool(
        replies: impl IntoIterator<Item = Result<ModelResponse, ModelError>>,
    ) -> Self {
        Self {
            caps: ModelCapabilities {
                input_kinds: vec![
                    ContentKind::Text,
                    ContentKind::ToolCall,
                    ContentKind::ToolResult,
                ],
                tool_calling: true,
                ..ModelCapabilities::text_only()
            },
            responses: Mutex::new(replies.into_iter().collect()),
            requests: Mutex::default(),
        }
    }
}

impl ModelAdapter for Conversation {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.caps)
    }
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(request.clone());
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected extra model call")
        })
    }
}

pub(super) fn call(id: &str, arguments: Value) -> ContentBlock {
    ContentBlock::ToolCall {
        call_id: id.into(),
        name: "order".into(),
        arguments,
    }
}
