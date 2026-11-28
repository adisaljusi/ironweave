//! Host-owned tool declarations, private permissions and dispatch.
mod context;
pub use context::{ToolContext, ToolOutput};
mod policy;
use crate::{SchemaValidator, ToolDefinition};
pub use policy::*;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};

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
    #[error("tool {0} requires approval")]
    ApprovalRequired(String),
    #[error("receiver resource version changed to {0}")]
    VersionChanged(u64),
    #[error("external result required for call {0}")]
    ExternalResultRequired(String),
    #[error("tool execution failed: {0}")]
    Handler(String),
}

type ToolFuture = Pin<Box<dyn Future<Output = Result<ToolOutput, ToolError>> + Send>>;
/// A validated, decoded call. Dispatch only after all siblings pass preflight.
pub type PreparedTool = Box<dyn FnOnce() -> ToolFuture + Send>;
type Prepare =
    Box<dyn Fn(&str, Value, ToolContext) -> Result<PreparedTool, ToolError> + Send + Sync>;
struct Entry {
    policy: ToolPolicy,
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
        self.register_with_policy(name, description, ToolPolicy::default(), handler)
    }
    pub fn register_with_policy<I, F, Fut>(
        &mut self,
        name: &str,
        description: &str,
        policy: ToolPolicy,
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
        self.insert_typed::<I>(name, description, policy, prepare)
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
        self.insert_typed::<I>(name, description, ToolPolicy::default(), prepare)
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
            ToolPolicy::default(),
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
        policy: ToolPolicy,
        prepare: Prepare,
    ) -> Result<(), ToolError> {
        self.insert(
            ToolDefinition {
                name: name.into(),
                description: description.into(),
                parameters: schemars::schema_for!(I).to_value(),
                strict: false,
            },
            policy,
            prepare,
        )
    }

    fn insert(
        &mut self,
        definition: ToolDefinition,
        policy: ToolPolicy,
        prepare: Prepare,
    ) -> Result<(), ToolError> {
        if self.entries.contains_key(&definition.name) {
            return Err(ToolError::Duplicate(definition.name));
        }
        let validator = SchemaValidator::new(&definition.parameters)
            .map_err(|e| ToolError::Schema(e.to_string()))?;
        self.entries.insert(
            definition.name.clone(),
            Entry {
                policy,
                definition,
                validator,
                prepare,
            },
        );
        Ok(())
    }
    pub fn policy(&self, name: &str) -> Result<&ToolPolicy, ToolError> {
        self.entries
            .get(name)
            .map(|entry| &entry.policy)
            .ok_or_else(|| ToolError::Unknown(name.into()))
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
