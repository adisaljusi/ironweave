//! Credential-free model fixture. The order status comes from the registered lookup handler.
use ironweave::{agent::*, *};
use ironweave_retrieval::{Chunk, Document, MemoryIndex, register_retrieval_tool};
use ironweave_runtime::DiagnosticSink;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::{error::Error, sync::Arc};
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Lookup {
    order: String,
}

struct OrderModel(ModelCapabilities);
impl ModelAdapter for OrderModel {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.0)
    }
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            let block = match request
                .messages
                .last()
                .map(|m| (&m.role, m.content.as_slice()))
            {
                Some((Role::User, [ContentBlock::Text(query)]))
                    if request.options.tools.iter().any(|t| t.name == "retrieve") =>
                {
                    ContentBlock::ToolCall {
                        call_id: "policy-1".into(),
                        name: "retrieve".into(),
                        arguments: json!({"query":query}),
                    }
                }
                Some((Role::User, _)) => ContentBlock::ToolCall {
                    call_id: "lookup-1".into(),
                    name: "lookup".into(),
                    arguments: json!({"order":"A-104"}),
                },
                Some((Role::Tool, [ContentBlock::ToolResult { call_id, output }]))
                    if call_id == "lookup-1" || call_id == "policy-1" =>
                {
                    ContentBlock::text(output)
                }
                _ => {
                    return Err(ModelError::InvalidRequest {
                        reason: "fixture expected an order lookup result",
                    });
                }
            };
            Ok(ModelResponse {
                model: request.model.clone(),
                content: vec![block],
                usage: None,
                provider_metadata: Default::default(),
            })
        })
    }
}
fn model() -> Arc<OrderModel> {
    Arc::new(OrderModel(ModelCapabilities {
        input_kinds: vec![
            ContentKind::Text,
            ContentKind::ToolCall,
            ContentKind::ToolResult,
        ],
        tool_calling: true,
        ..ModelCapabilities::text_only()
    }))
}
pub async fn run() -> Result<(), Box<dyn Error>> {
    let mut registry = ToolRegistry::default();
    registry.register(
        "lookup",
        "Look up an order for the signed-in customer",
        |input: Lookup, context| async move {
            match (context.principal(), input.order.as_str()) {
                ("customer-7", "A-104") => Ok(ToolOutput::new("Order A-104 is processing.")),
                _ => Err(ToolError::Handler("Order unavailable".into())),
            }
        },
    )?;
    let config = AgentConfig::new(
        RunIdentity {
            thread: "support".into(),
            run: "lookup".into(),
            parent: None,
        },
        ToolContext::new("customer-7", ["lookup"]),
    );
    let request = ModelRequest {
        model: ModelId::from_config(Some("scripted-order-agent"))?,
        messages: vec![Message::user("Check order A-104")],
        options: Default::default(),
    };
    let result = Agent::new(model(), registry)
        .invoke(request, config)
        .await?;
    if let Some([ContentBlock::Text(answer)]) = result.messages.last().map(|m| m.content.as_slice())
    {
        println!("{answer}");
    }
    println!("Completed {} model calls", result.model_calls);
    Ok(())
}

pub(crate) const POLICY_QUERY: &str = "delivery note changes";
pub(crate) const POLICY_MODEL: &str = "scripted-order-policy";

pub(crate) async fn policy(
    query: &str,
    identity: RunIdentity,
    diagnostics: Option<DiagnosticSink>,
) -> Result<Chunk, Box<dyn Error + Send + Sync>> {
    let edition: ironweave_retrieval::Metadata = [("edition".into(), "1".into())].into();
    let index = MemoryIndex::new([
        Document::load(
            "delivery",
            &include_bytes!("../../../fixtures/orders/policies/delivery.txt")[..],
            edition.clone(),
        )?,
        Document::load(
            "returns",
            &include_bytes!("../../../fixtures/orders/policies/returns.txt")[..],
            edition,
        )?,
    ])?;
    let mut tools = ToolRegistry::default();
    register_retrieval_tool(&mut tools, Arc::new(index), 1)?;
    let mut config = AgentConfig::new(identity, ToolContext::new("order-support", ["retrieve"]));
    config.diagnostics = diagnostics;
    let request = ModelRequest {
        model: ModelId::from_config(Some(POLICY_MODEL))?,
        messages: vec![Message::user(query)],
        options: Default::default(),
    };
    let outcome = Agent::new(model(), tools).invoke(request, config).await?;
    let Some([ContentBlock::Text(answer)]) = outcome.messages.last().map(|m| m.content.as_slice())
    else {
        return Err("missing policy answer".into());
    };
    serde_json::from_str::<Vec<Chunk>>(answer)?
        .into_iter()
        .next()
        .ok_or_else(|| "no matching policy".into())
}
