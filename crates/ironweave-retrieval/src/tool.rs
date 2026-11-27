use crate::Retriever;
use ironweave_core::{ToolError, ToolOutput, ToolRegistry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Search {
    #[schemars(length(min = 1))]
    query: String,
}

/// Register `retrieve` in an existing agent registry. Results are a JSON array of ranked chunks.
pub fn register_retrieval_tool(
    registry: &mut ToolRegistry,
    retriever: Arc<dyn Retriever>,
    limit: usize,
) -> Result<(), ToolError> {
    registry.register(
        "retrieve",
        "Find source-attributed passages for a question",
        move |input: Search, _| {
            let retriever = Arc::clone(&retriever);
            async move {
                let chunks = retriever
                    .retrieve(&input.query, limit)
                    .await
                    .map_err(|e| ToolError::Handler(e.to_string()))?;
                if chunks.iter().any(|p| !p.has_provenance()) {
                    return Err(ToolError::Handler("invalid evidence from retriever".into()));
                }
                serde_json::to_string(&chunks)
                    .map(ToolOutput::new)
                    .map_err(|e| ToolError::Handler(e.to_string()))
            }
        },
    )
}
