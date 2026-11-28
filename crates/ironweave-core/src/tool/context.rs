use super::ToolOperation;
use crate::MemoryHandle;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Caller identity and grants come from the embedding host and are never serialized.
#[derive(Clone)]
pub struct ToolContext {
    principal: Arc<str>,
    operation: Option<Arc<ToolOperation>>,
    memory: Option<MemoryHandle>,
    pub(super) allowed: Arc<BTreeSet<String>>,
    pub(super) external: Arc<BTreeMap<String, ExternalResult>>,
    progress: Option<Arc<dyn Fn(Value) + Send + Sync>>,
}
impl ToolContext {
    pub fn new(
        principal: impl Into<Arc<str>>,
        allowed: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            principal: principal.into(),
            operation: None,
            memory: None,
            allowed: Arc::new(allowed.into_iter().map(Into::into).collect()),
            external: Default::default(),
            progress: None,
        }
    }
    /// Grant this run access to the host-selected subject's cross-thread memory.
    pub fn with_memory(mut self, memory: MemoryHandle) -> Self {
        self.memory = Some(memory);
        self
    }
    pub fn memory(&self) -> Option<&MemoryHandle> {
        self.memory.as_ref()
    }
    /// Supply a result that is valid only for this call ID, tool and exact argument value.
    pub fn with_external_result(
        mut self,
        id: &str,
        tool: &str,
        arguments: Value,
        result: ToolOutput,
    ) -> Self {
        Arc::make_mut(&mut self.external).insert(
            id.into(),
            ExternalResult {
                tool: tool.into(),
                arguments,
                result,
            },
        );
        self
    }
    pub fn operation(&self) -> Option<&ToolOperation> {
        self.operation.as_deref()
    }
    pub fn with_operation(mut self, operation: ToolOperation) -> Self {
        self.operation = Some(Arc::new(operation));
        self
    }
    pub fn principal(&self) -> &str {
        &self.principal
    }
    pub fn with_progress(&self, emit: impl Fn(Value) + Send + Sync + 'static) -> Self {
        Self {
            progress: Some(Arc::new(emit)),
            ..self.clone()
        }
    }
    pub fn progress(&self, payload: Value) {
        if let Some(emit) = &self.progress {
            emit(payload)
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ToolOutput {
    pub output: String,
    /// Host application state updates, committed with the tool result.
    pub updates: BTreeMap<String, Value>,
}
impl ToolOutput {
    pub fn new(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            updates: Default::default(),
        }
    }
}
#[derive(Clone)]
pub(super) struct ExternalResult {
    pub(super) tool: String,
    pub(super) arguments: Value,
    pub(super) result: ToolOutput,
}
