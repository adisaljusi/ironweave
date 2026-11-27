//! A host can inject a planning list shared by selected specialists.
use crate::{ToolDefinition, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};
use std::sync::{Arc, RwLock};

#[derive(Clone, Default)]
pub struct PlanningList {
    steps: Arc<RwLock<Vec<String>>>,
}
impl PlanningList {
    pub fn steps(&self) -> Result<Vec<String>, ToolError> {
        Ok(self
            .steps
            .read()
            .map_err(|_| ToolError::Handler("plan unavailable".into()))?
            .clone())
    }
    /// Install a tool to read the list, or replace it with an ordered array.
    pub fn register(&self, tools: &mut ToolRegistry) -> Result<(), ToolError> {
        let list = self.clone();
        tools.register_dynamic(ToolDefinition {
            name:"plan".into(),
            description:"Read the planning list, or replace it by passing steps".into(),
            parameters:json!({"type":"object","properties":{"steps":{"type":"array","items":{"type":"string"}}},"additionalProperties":false}),
            strict:false,
        }, move |_, args, _| {
            let result = list.apply(args);
            async move { result }
        })
    }
    fn apply(&self, mut args: Value) -> Result<ToolOutput, ToolError> {
        if let Some(steps) = args.get_mut("steps") {
            let replacement = serde_json::from_value(steps.take())
                .map_err(|_| ToolError::Arguments("plan".into()))?;
            *self
                .steps
                .write()
                .map_err(|_| ToolError::Handler("plan unavailable".into()))? = replacement;
            Ok(ToolOutput::new("saved"))
        } else {
            Ok(ToolOutput::new(json!(self.steps()?).to_string()))
        }
    }
}
