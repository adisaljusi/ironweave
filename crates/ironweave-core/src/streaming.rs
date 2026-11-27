use std::pin::Pin;

use futures_core::Stream;

use crate::{ModelAdapter, ModelError, ModelRequest, ModelResponse, validate};

/// Incremental fragments arrive in wire order. Indices identify the originating output item
/// and, for multi-part items, its content block. Only a completed response contains tool calls
/// ready for schema validation and dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelEvent {
    TextDelta {
        output_index: usize,
        content_index: usize,
        delta: String,
    },
    RefusalDelta {
        output_index: usize,
        content_index: usize,
        delta: String,
    },
    ToolArgumentsDelta {
        output_index: usize,
        call_id: String,
        delta: String,
    },
    Completed(ModelResponse),
}

pub type ModelStream<'a> = Pin<Box<dyn Stream<Item = Result<ModelEvent, ModelError>> + Send + 'a>>;

/// Checks the request before handing it to the adapter. Poll the stream for provider events
/// and transport failures. Dropping the stream releases local transport resources.
pub fn stream<'a>(
    adapter: &'a dyn ModelAdapter,
    request: &'a ModelRequest,
) -> Result<ModelStream<'a>, ModelError> {
    let capabilities = adapter.capabilities(&request.model)?;
    validate(capabilities, request)?;
    if !capabilities.streaming {
        return Err(ModelError::UnsupportedOption {
            option: "streaming",
        });
    }
    adapter.stream(request)
}
