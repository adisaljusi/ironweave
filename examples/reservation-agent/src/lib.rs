//! Downstream reservation definition shared by the embedded and worker hosts.
mod model;
use ironweave::{agent::*, *};
use ironweave_runtime::ThreadKey;
use schemars::JsonSchema;
use serde::Deserialize;
use std::{path::Path, sync::Arc};

pub const CALL: &str = "proposal-7";
pub const FRAGMENT: &str = "Checking stock.";
pub const RUN: &str = "reservation-1";
pub const MODEL: &str = "scripted-reservation";
pub const VERSION: &str = "1";
pub const SCHEMA: &str = "reservation-state-1";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Stock {
    sku: String,
    quantity: u32,
}

pub fn definition(dir: &Path, version: &str, schema: &str) -> AgentDefinition {
    let dir = dir.to_owned();
    AgentDefinition::new("reservation", version, schema, move |id: &ModelId| {
        if id.as_str() != MODEL {
            return Err(ModelError::MissingConfiguration { field: "model" }.into());
        }
        let mut tools = ToolRegistry::default();
        let receiver = dir.join("receiver-attempts");
        tools.register(
            "reserve_stock",
            "Reserve stock for a SKU",
            move |stock: Stock, _| {
                let receiver = receiver.clone();
                async move {
                    std::fs::write(receiver, format!("{} {}", stock.sku, stock.quantity))
                        .map_err(|e| ToolError::Handler(e.to_string()))?;
                    Err(ToolError::Handler("reservation requires approval".into()))
                }
            },
        )?;
        let agent = Agent::new(Arc::new(model::Script::new(dir.clone())), tools);
        if dir.join("with-retry").exists() {
            Ok(agent.with_middleware(Arc::new(ironweave::middleware::RetryModel::new(1))))
        } else {
            Ok(agent)
        }
    })
}

pub fn thread() -> ThreadKey {
    ThreadKey::new("warehouse", "stock")
}

pub fn config() -> AgentConfig {
    AgentConfig::new(
        RunIdentity {
            thread: thread().thread,
            run: RUN.into(),
            parent: None,
        },
        ToolContext::new("operator", ["reserve_stock"]),
    )
}

pub fn request() -> Result<ModelRequest, ModelError> {
    Ok(ModelRequest {
        model: ModelId::from_config(Some(MODEL))?,
        messages: vec![Message::user("Reserve two units of SKU-7")],
        options: Default::default(),
    })
}
