//! Host-owned tool declarations, private permissions and dispatch.
use crate::{MemoryHandle, SchemaValidator, ToolDefinition};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
    sync::Arc,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ToolError {
    #[error("duplicate tool: {0}")]
    Duplicate(String),
    #[error("invalid tool schema: {0}")]
    Schema(String),
    #[error("unknown tool: {0}")]
    Unknown(String),
    #[error("tool permission denied: {0}")]
    Denied(String),
    #[error("invalid arguments for tool: {0}")]
    Arguments(String),
    #[error("external result required for call {0}")]
    ExternalResultRequired(String),
    #[error("tool execution failed: {0}")]
    Handler(String),
}

/// Caller identity and grants come from the embedding host and are never serialized.
#[derive(Clone)]
pub struct ToolContext {
    principal: Arc<str>,
    memory: Option<MemoryHandle>,
    allowed: Arc<BTreeSet<String>>,
    external: Arc<BTreeMap<String, ExternalResult>>,
    progress: Option<Arc<dyn Fn(Value) + Send + Sync>>,
}
impl ToolContext {
    pub fn new(
        principal: impl Into<Arc<str>>,
        allowed: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            principal: principal.into(),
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
struct ExternalResult {
    tool: String,
    arguments: Value,
    result: ToolOutput,
}
type ToolFuture = Pin<Box<dyn Future<Output = Result<ToolOutput, ToolError>> + Send>>;
/// A validated, decoded call. Dispatch only after all siblings pass preflight.
pub type PreparedTool = Box<dyn FnOnce() -> ToolFuture + Send>;
type Prepare =
    Box<dyn Fn(&str, Value, ToolContext) -> Result<PreparedTool, ToolError> + Send + Sync>;
struct Entry {
    definition: ToolDefinition,
    validator: SchemaValidator,
    prepare: Prepare,
}

#[derive(Default)]
pub struct ToolRegistry {
    entries: BTreeMap<String, Entry>,
}
impl ToolRegistry {
    /// Derive a model-facing schema and compile its validator once, without network or file access.
    pub fn register<I, F, Fut>(
        &mut self,
        name: &str,
        description: &str,
        handler: F,
    ) -> Result<(), ToolError>
    where
        I: DeserializeOwned + JsonSchema + Send + 'static,
        F: Fn(I, ToolContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ToolOutput, ToolError>> + Send + 'static,
    {
        let tool_name = name.to_owned();
        let handler = Arc::new(handler);
        let prepare: Prepare = Box::new(move |_, value, context| {
            let input = serde_json::from_value(value)
                .map_err(|_| ToolError::Arguments(tool_name.clone()))?;
            let handler = handler.clone();
            Ok(Box::new(move || Box::pin(handler(input, context))))
        });
        self.insert_typed::<I>(name, description, prepare)
    }
    /// Declare a tool executed outside this process. Its result must come from the run host.
    pub fn register_external<I: DeserializeOwned + JsonSchema>(
        &mut self,
        name: &str,
        description: &str,
    ) -> Result<(), ToolError> {
        let tool = name.to_owned();
        let prepare: Prepare = Box::new(move |id, value, context| {
            let external = context
                .external
                .get(id)
                .filter(|e| e.tool == tool && e.arguments == value)
                .ok_or_else(|| ToolError::ExternalResultRequired(id.into()))?;
            serde_json::from_value::<I>(value).map_err(|_| ToolError::Arguments(tool.clone()))?;
            let result = external.result.clone();
            Ok(Box::new(move || Box::pin(async move { Ok(result) })))
        });
        self.insert_typed::<I>(name, description, prepare)
    }
    /// Register a discovered declaration. Permissions and argument validation run during
    /// batch preflight, before the handler receives the original model call ID.
    pub fn register_dynamic<F, Fut>(
        &mut self,
        definition: ToolDefinition,
        handler: F,
    ) -> Result<(), ToolError>
    where
        F: Fn(String, Value, ToolContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ToolOutput, ToolError>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        self.insert(
            definition,
            Box::new(move |id, value, context| {
                let handler = handler.clone();
                let id = id.to_owned();
                Ok(Box::new(move || Box::pin(handler(id, value, context))))
            }),
        )
    }

    fn insert_typed<I: JsonSchema>(
        &mut self,
        name: &str,
        description: &str,
        prepare: Prepare,
    ) -> Result<(), ToolError> {
        self.insert(
            ToolDefinition {
                name: name.into(),
                description: description.into(),
                parameters: schemars::schema_for!(I).to_value(),
                strict: false,
            },
            prepare,
        )
    }

    fn insert(&mut self, definition: ToolDefinition, prepare: Prepare) -> Result<(), ToolError> {
        if self.entries.contains_key(&definition.name) {
            return Err(ToolError::Duplicate(definition.name));
        }
        let validator = SchemaValidator::new(&definition.parameters)
            .map_err(|e| ToolError::Schema(e.to_string()))?;
        self.entries.insert(
            definition.name.clone(),
            Entry {
                definition,
                validator,
                prepare,
            },
        );
        Ok(())
    }
    pub fn definitions(&self, context: &ToolContext) -> Vec<ToolDefinition> {
        self.entries
            .values()
            .filter(|e| context.allowed.contains(&e.definition.name))
            .map(|e| e.definition.clone())
            .collect()
    }
    pub fn prepare(
        &self,
        id: &str,
        name: &str,
        arguments: Value,
        context: ToolContext,
    ) -> Result<PreparedTool, ToolError> {
        let entry = self
            .entries
            .get(name)
            .ok_or_else(|| ToolError::Unknown(name.into()))?;
        if !context.allowed.contains(name) {
            return Err(ToolError::Denied(name.into()));
        }
        if entry.validator.validate(&arguments).is_err() {
            return Err(ToolError::Arguments(name.into()));
        }
        (entry.prepare)(id, arguments, context)
    }
}
