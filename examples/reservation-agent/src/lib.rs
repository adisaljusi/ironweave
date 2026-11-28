//! Downstream reservation definition shared by the embedded and worker hosts.
pub mod gates;
mod model;
pub mod receiver;
mod tool_audit;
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
    let review_dir = dir.to_owned();
    let dir = dir.to_owned();
    AgentDefinition::new("reservation", version, schema, move |id: &ModelId| {
        if id.as_str() != MODEL {
            return Err(ModelError::MissingConfiguration { field: "model" }.into());
        }
        let tools = stock_tools(&dir)?;
        let mut agent = Agent::new(Arc::new(model::Script::new(dir.clone())), tools);
        if dir.join("audit-middleware").exists() {
            agent = agent.with_middleware(Arc::new(tool_audit::ToolAudit(
                dir.join("middleware-calls"),
            )));
        }
        if dir.join("with-retry").exists() {
            Ok(agent.with_middleware(Arc::new(ironweave::middleware::RetryModel::new(1))))
        } else {
            Ok(agent)
        }
    })
    .with_review_tools(move || stock_tools(&review_dir))
}

fn stock_tools(dir: &Path) -> Result<ToolRegistry, AgentError> {
    let mut tools = ToolRegistry::default();
    let receiver_dir = dir.to_owned();
    let keyed = !dir.join("unkeyed").exists();
    tools.register_with_policy(
        "reserve_stock",
        "Reserve stock for a SKU",
        ToolPolicy {
            review: ReviewPolicy::Required,
            retry: if keyed {
                RetryCapability::Keyed
            } else {
                RetryCapability::Unkeyed
            },
            ..Default::default()
        },
        move |stock: Stock, context| {
            let dir = receiver_dir.clone();
            async move {
                let op = context
                    .operation()
                    .ok_or_else(|| ToolError::Handler("missing approved operation".into()))?;
                let receiver = receiver::Receiver::open(&dir)
                    .await
                    .map_err(|e| ToolError::Handler(e.to_string()))?;
                let result = receiver.reserve(&op.operation_key, stock, keyed).await?;
                if dir.join("hold-reply").exists() {
                    std::fs::write(dir.join("receiver-committed"), [])
                        .map_err(|e| ToolError::Handler(e.to_string()))?;
                    while !dir.join("drop-reply").exists() {
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                    return Err(ToolError::Handler("receiver connection lost".into()));
                }
                Ok(result)
            }
        },
    )?;
    if dir.join("availability-sibling").exists() {
        let unavailable = dir.join("version-unavailable");
        tools.register_with_policy(
            "available_stock",
            "Check stock availability",
            ToolPolicy {
                resource_version: Some(Arc::new(move |_, _| {
                    if unavailable.exists() {
                        Err(ToolError::Handler("stock version lookup failed".into()))
                    } else {
                        Ok(1)
                    }
                })),
                ..Default::default()
            },
            |_: Stock, _| async { Ok(ToolOutput::new("available")) },
        )?;
    }
    Ok(tools)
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
        ToolContext::new("operator", ["reserve_stock", "available_stock"]),
    )
}

pub fn request() -> Result<ModelRequest, ModelError> {
    Ok(ModelRequest {
        model: ModelId::from_config(Some(MODEL))?,
        messages: vec![Message::user("Reserve two units of SKU-7")],
        options: Default::default(),
    })
}
