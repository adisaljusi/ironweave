use std::collections::BTreeMap;

use serde_json::Value;

/// Keys are provider namespaces. Each adapter defines the shape of its value.
pub type ProviderMetadata = BTreeMap<String, Value>;

/// A model-facing declaration of a local tool.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    /// JSON Schema for the named tool's arguments.
    pub parameters: Value,
    pub strict: bool,
}

/// A request for a schema-constrained response.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OutputSchema {
    pub name: String,
    pub schema: Value,
    pub strict: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModelOptions {
    pub tools: Vec<ToolDefinition>,
    pub output_schema: Option<OutputSchema>,
    pub max_output_tokens: Option<u32>,
    pub provider_options: ProviderMetadata,
}
