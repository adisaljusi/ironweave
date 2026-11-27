use ironweave::{
    ContentBlock, ContentKind, Message, ModelAdapter, ModelCapabilities, ModelError, ModelFuture,
    ModelId, ModelRequest, ModelResponse, Role, ToolContext,
    agent::{AgentConfig, RunIdentity},
};
use ironweave_retrieval::{Chunk, RetrievalFuture, Retriever};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const QUERY: &str = "delivery note changes";

pub fn identity() -> RunIdentity {
    RunIdentity {
        thread: "test".into(),
        run: "rag".into(),
        parent: None,
    }
}

pub fn model_id() -> ModelId {
    ModelId::from_config(Some("policy-fixture")).unwrap()
}

pub fn config() -> AgentConfig {
    AgentConfig::new(identity(), ToolContext::new("reader", ["retrieve"]))
}

pub fn request(query: &str) -> ModelRequest {
    ModelRequest {
        model: model_id(),
        messages: vec![Message::user(query)],
        options: Default::default(),
    }
}

pub struct Counting(pub Box<dyn Retriever>, pub AtomicUsize);
impl Retriever for Counting {
    fn retrieve<'a>(&'a self, query: &'a str, limit: usize) -> RetrievalFuture<'a> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.retrieve(query, limit)
    }
}

pub struct PolicyModel {
    caps: ModelCapabilities,
    pub calls: AtomicUsize,
    selection: Option<serde_json::Value>,
}
impl Default for PolicyModel {
    fn default() -> Self {
        Self {
            selection: None,
            caps: ModelCapabilities {
                input_kinds: vec![
                    ContentKind::Text,
                    ContentKind::ToolCall,
                    ContentKind::ToolResult,
                ],
                tool_calling: true,
                ..ModelCapabilities::text_only()
            },
            calls: AtomicUsize::default(),
        }
    }
}
impl PolicyModel {
    pub fn return_selection(selection: serde_json::Value) -> Self {
        Self {
            selection: Some(selection),
            ..Self::default()
        }
    }
}
impl ModelAdapter for PolicyModel {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.caps)
    }

    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let last = request.messages.last().unwrap();
            let content = match (last.role, last.content.as_slice()) {
                (Role::User, [ContentBlock::Text(text)]) if text == "hello" => {
                    ContentBlock::text("Hello!")
                }
                (Role::User, [ContentBlock::Text(text)]) if text == QUERY => {
                    ContentBlock::ToolCall {
                        call_id: "search-1".into(),
                        name: "retrieve".into(),
                        arguments: json!({"query":text}),
                    }
                }
                (Role::Tool, [ContentBlock::ToolResult { call_id, output }])
                    if call_id == "search-1" =>
                {
                    let chunks: Vec<Chunk> = serde_json::from_str(output).unwrap();
                    ContentBlock::text(format!(
                        "{} [{} / {}]",
                        chunks[0].text,
                        chunks[0].citation.source_id.as_str(),
                        chunks[0].citation.chunk_id.as_str()
                    ))
                }
                (Role::User, [ContentBlock::Text(evidence)]) => {
                    let chunks: Vec<Chunk> = serde_json::from_str(evidence).unwrap();
                    ContentBlock::text(
                        self.selection
                            .clone()
                            .unwrap_or_else(
                                || json!({"citation":chunks[0].citation, "quote":chunks[0].text}),
                            )
                            .to_string(),
                    )
                }
                _ => {
                    return Err(ModelError::InvalidRequest {
                        reason: "unexpected fixture input",
                    });
                }
            };
            Ok(ModelResponse {
                model: request.model.clone(),
                content: vec![content],
                usage: None,
                provider_metadata: Default::default(),
            })
        })
    }
}
