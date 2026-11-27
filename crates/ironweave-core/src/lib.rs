//! Provider-independent contracts for a direct model call.

use std::{error::Error, future::Future, pin::Pin};

use thiserror::Error;

/// The model selected by the host.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelId(String);

impl ModelId {
    /// Reads the host's model setting. An absent or blank setting is a configuration error.
    pub fn from_config(value: Option<&str>) -> Result<Self, ModelError> {
        let id = value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or(ModelError::MissingConfiguration { field: "model" })?;
        Ok(Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentKind {
    Text,
    Image,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentBlock {
    Text(String),
    Image { media_type: String, data: Vec<u8> },
}

impl ContentBlock {
    pub const fn kind(&self) -> ContentKind {
        match self {
            Self::Text(_) => ContentKind::Text,
            Self::Image { .. } => ContentKind::Image,
        }
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    /// Blocks in presentation order.
    pub content: Vec<ContentBlock>,
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: vec![ContentBlock::text(text)],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRequest {
    pub model: ModelId,
    /// Conversation in chronological order.
    pub messages: Vec<Message>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelResponse {
    pub model: ModelId,
    /// Blocks in the order the model returned them.
    pub content: Vec<ContentBlock>,
    /// Absent when the adapter has no usage report.
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub input_kinds: Vec<ContentKind>,
}

impl ModelCapabilities {
    pub fn text_only() -> Self {
        Self {
            input_kinds: vec![ContentKind::Text],
        }
    }
}

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("model does not support {kind:?} input")]
    UnsupportedCapability { kind: ContentKind },
    #[error("missing configuration for {field}")]
    MissingConfiguration { field: &'static str },
    #[error("model adapter failed: {0}")]
    Adapter(#[source] Box<dyn Error + Send + Sync>),
}

pub type ModelFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ModelResponse, ModelError>> + Send + 'a>>;

/// An adapter reports what the selected model accepts and executes one model request.
///
/// ```
/// use ironweave_core::{ModelAdapter, ModelError, ModelRequest, ModelResponse, invoke};
///
/// async fn ask(model: &dyn ModelAdapter, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
///     invoke(model, request).await
/// }
/// ```
pub trait ModelAdapter: Send + Sync {
    fn capabilities(&self, model: &ModelId) -> Result<&ModelCapabilities, ModelError>;
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a>;
}

/// Invokes a model directly on the caller's executor.
/// An unsupported input fails before the adapter's generation handler is called.
pub async fn invoke(
    adapter: &dyn ModelAdapter,
    request: &ModelRequest,
) -> Result<ModelResponse, ModelError> {
    let capabilities = adapter.capabilities(&request.model)?;
    for message in &request.messages {
        for block in &message.content {
            let kind = block.kind();
            if !capabilities.input_kinds.contains(&kind) {
                return Err(ModelError::UnsupportedCapability { kind });
            }
        }
    }
    adapter.generate(request).await
}
