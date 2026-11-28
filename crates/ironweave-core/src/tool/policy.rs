use super::{ToolContext, ToolError};
use serde_json::Value;
use std::sync::Arc;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewPolicy {
    #[default]
    Automatic,
    Required,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryCapability {
    #[default]
    Unkeyed,
    /// The receiver atomically deduplicates the operation key and retains its original output.
    Keyed,
}

/// Read a precondition while preparing a new proposal. The receiver enforces it at mutation.
pub type ResourceVersion = dyn Fn(&Value, &ToolContext) -> Result<u64, ToolError> + Send + Sync;

#[derive(Default, Clone)]
pub struct ToolPolicy {
    pub review: ReviewPolicy,
    pub retry: RetryCapability,
    pub resource_version: Option<Arc<ResourceVersion>>,
}

/// The execution host supplies these fields to a validated handler outside the model schema.
#[derive(Clone, Debug)]
pub struct ToolOperation {
    pub operation_key: String,
    pub call_id: String,
    pub provider_call_id: String,
    pub arguments: Value,
    pub resource_version: Option<u64>,
}
