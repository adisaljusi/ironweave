//! Provider-independent contracts for a direct model call.

use std::{error::Error, future::Future, pin::Pin};

use thiserror::Error;

mod message;
mod options;
#[cfg(feature = "schema")]
mod schema;
mod store;
mod streaming;
#[cfg(feature = "schema")]
pub use schema::{SchemaError, SchemaValidator};
pub use store::{
    InMemoryStore, MemoryError, MemoryFuture, MemoryHandle, MemoryNamespace, MemoryStore,
    SubjectId, TenantId,
};
#[cfg(feature = "tools")]
mod tool;
#[cfg(feature = "tools")]
pub use tool::{
    PreparedTool, ResourceVersion, RetryCapability, ReviewPolicy, ToolContext, ToolError,
    ToolOperation, ToolOutput, ToolPolicy, ToolRegistry,
};

pub use message::{ContentBlock, ContentKind, Message, Role};
pub use options::{ModelOptions, OutputSchema, ProviderMetadata, ToolDefinition};
pub use streaming::{ModelEvent, ModelStream, stream};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRequest {
    pub model: ModelId,
    /// Conversation in chronological order.
    pub messages: Vec<Message>,
    pub options: ModelOptions,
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
    /// Additional response properties and usage details reported by the provider.
    pub provider_metadata: ProviderMetadata,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub input_kinds: Vec<ContentKind>,
    pub streaming: bool,
    pub tool_calling: bool,
    pub structured_output: bool,
}

impl ModelCapabilities {
    pub fn text_only() -> Self {
        Self {
            input_kinds: vec![ContentKind::Text],
            streaming: false,
            tool_calling: false,
            structured_output: false,
        }
    }
}

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("model does not support {kind:?} input")]
    UnsupportedCapability { kind: ContentKind },
    #[error("missing configuration for {field}")]
    MissingConfiguration { field: &'static str },
    #[error("model does not support {option}")]
    UnsupportedOption { option: &'static str },
    #[error("invalid model request: {reason}")]
    InvalidRequest { reason: &'static str },
    #[error("provider transport failed")]
    Transport,
    #[error("provider rate limit reached")]
    RateLimited,
    #[error("provider returned status {status}")]
    ProviderStatus { status: u16 },
    #[error("provider failed to complete the response")]
    ProviderFailed,
    #[error("invalid model response: {reason}")]
    InvalidResponse { reason: &'static str },
    #[error("model adapter failed: {0}")]
    Adapter(#[source] Box<dyn Error + Send + Sync>),
}

pub type ModelFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ModelResponse, ModelError>> + Send + 'a>>;

/// A caller's complete acceptance check for reusing a model response. The check is pure
/// and may be applied to either a prior response or a fresh result.
pub type ResponseAdmission<'a> = dyn Fn(&ModelResponse) -> bool + Sync + 'a;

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

    /// Generates with a caller-supplied condition for response reuse. A fresh response is
    /// still returned when rejected so the caller can report or correct it. Adapters that
    /// always generate fresh responses can use the default.
    fn generate_with_admission<'a>(
        &'a self,
        request: &'a ModelRequest,
        _admit: &'a ResponseAdmission<'a>,
    ) -> ModelFuture<'a> {
        self.generate(request)
    }

    /// Opens a pull-based stream. Dropping it releases the consumer's request.
    /// Yield a single terminal completion or error, then end the stream.
    fn stream<'a>(&'a self, _request: &'a ModelRequest) -> Result<ModelStream<'a>, ModelError> {
        Err(ModelError::UnsupportedOption {
            option: "streaming",
        })
    }
}

/// Invokes a model directly on the caller's executor.
/// An unsupported input fails before the adapter's generation handler is called.
pub async fn invoke(
    adapter: &dyn ModelAdapter,
    request: &ModelRequest,
) -> Result<ModelResponse, ModelError> {
    validate(adapter.capabilities(&request.model)?, request)?;
    adapter.generate(request).await
}

/// Invokes after capability checks, supplying the caller's full validation criteria to
/// adapters that reuse results. The caller still validates the returned response.
pub async fn invoke_with_admission(
    adapter: &dyn ModelAdapter,
    request: &ModelRequest,
    admit: &ResponseAdmission<'_>,
) -> Result<ModelResponse, ModelError> {
    validate(adapter.capabilities(&request.model)?, request)?;
    adapter.generate_with_admission(request, admit).await
}

fn validate(capabilities: &ModelCapabilities, request: &ModelRequest) -> Result<(), ModelError> {
    if !request.options.tools.is_empty() && !capabilities.tool_calling {
        return Err(ModelError::UnsupportedOption { option: "tools" });
    }
    if request.options.output_schema.is_some() && !capabilities.structured_output {
        return Err(ModelError::UnsupportedOption {
            option: "output_schema",
        });
    }
    for message in &request.messages {
        for block in &message.content {
            let kind = block.kind();
            if !capabilities.input_kinds.contains(&kind) {
                return Err(ModelError::UnsupportedCapability { kind });
            }
        }
    }
    Ok(())
}
