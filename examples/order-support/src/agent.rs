//! Credential-free model fixture. The order status comes from the registered lookup handler.
use ironweave::{agent::*, *};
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
                Some((Role::User, _)) => ContentBlock::ToolCall {
                    call_id: "lookup-1".into(),
                    name: "lookup".into(),
                    arguments: json!({"order":"A-104"}),
                },
                Some((Role::Tool, [ContentBlock::ToolResult { call_id, output }]))
                    if call_id == "lookup-1" =>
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
pub async fn run() -> Result<(), Box<dyn Error>> {
    let model = Arc::new(OrderModel(ModelCapabilities {
        input_kinds: vec![
            ContentKind::Text,
            ContentKind::ToolCall,
            ContentKind::ToolResult,
        ],
        tool_calling: true,
        ..ModelCapabilities::text_only()
    }));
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
    let result = Agent::new(model, registry).invoke(request, config).await?;
    if let Some([ContentBlock::Text(answer)]) = result.messages.last().map(|m| m.content.as_slice())
    {
        println!("{answer}");
    }
    println!("Completed {} model calls", result.model_calls);
    Ok(())
}
