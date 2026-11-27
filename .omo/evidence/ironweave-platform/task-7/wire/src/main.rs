use ironweave::{
    ContentKind, Message, ModelCapabilities, ModelId, ModelRequest,
    structured::{StructuredOutput, StructuredStrategy},
};
use ironweave_anthropic::{AnthropicMessages, MessagesConfig};
use ironweave_openai::{OpenAiResponses, ResponsesConfig};
use ironweave_testkit::http::Loopback;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Order {
    id: String,
    #[schemars(range(min = 1))]
    quantity: u16,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = Loopback::bind().await?;
    let address = endpoint.address()?;
    let model = ModelId::from_config(Some("fixture"))?;
    let request = ModelRequest {
        model: model.clone(),
        messages: vec![Message::user("Return order A-3.")],
        options: Default::default(),
    };
    let schema = StructuredOutput::<Order>::new("order")?;
    let native = OpenAiResponses::new(
        reqwest::Client::new(),
        ResponsesConfig {
            api_key: "fixture",
            model: model.clone(),
            endpoint: &format!("http://{address}/v1/responses"),
            capabilities: ModelCapabilities {
                structured_output: true,
                ..ModelCapabilities::text_only()
            },
        },
    )?;
    let tool = AnthropicMessages::new(
        reqwest::Client::builder(),
        MessagesConfig {
            api_key: "fixture",
            model,
            endpoint: &format!("http://{address}/v1/messages"),
            capabilities: ModelCapabilities {
                tool_calling: true,
                input_kinds: vec![
                    ContentKind::Text,
                    ContentKind::ToolCall,
                    ContentKind::ToolResult,
                ],
                ..ModelCapabilities::text_only()
            },
        },
    )?;
    let server = tokio::spawn(async move {
        let mut exchange = endpoint.receive().await.unwrap();
        let body: Value = serde_json::from_slice(&exchange.body).unwrap();
        assert_eq!(body["text"]["format"]["type"], "json_schema");
        assert_eq!(body["text"]["format"]["strict"], true);
        assert_eq!(
            body["text"]["format"]["schema"]["required"],
            json!(["id", "quantity"])
        );
        println!("{} strict native order schema", exchange.request_line);
        exchange.start(200, "application/json").await.unwrap();
        let reply = json!({"id":"response","model":"fixture","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":r#"{"id":"A-3","quantity":2}"#}]}]});
        exchange.write(reply.to_string().as_bytes()).await.unwrap();
        drop(exchange);
        for (id, quantity) in [("first", 0), ("second", 2)] {
            let mut exchange = endpoint.receive().await.unwrap();
            let body: Value = serde_json::from_slice(&exchange.body).unwrap();
            assert_eq!(body["tools"][0]["name"], "order");
            assert_eq!(
                body["tools"][0]["input_schema"]["properties"]["quantity"]["minimum"],
                1
            );
            if id == "second" {
                let messages = body["messages"].as_array().unwrap();
                assert_eq!(messages.len(), 3);
                assert_eq!(messages[1]["content"][0]["id"], "first");
                let feedback = &messages[2]["content"][0];
                assert_eq!(feedback["type"], "tool_result");
                assert_eq!(feedback["tool_use_id"], "first");
                assert!(feedback["content"].as_str().unwrap().contains("/quantity"));
                println!("{} correction: {}", exchange.request_line, feedback);
            }
            exchange.start(200, "application/json").await.unwrap();
            let reply = json!({"id":"reply","role":"assistant","type":"message","model":"fixture","stop_reason":"tool_use","usage":{"input_tokens":4,"output_tokens":2},"content":[{"type":"tool_use","id":id,"name":"order","input":{"id":"A-3","quantity":quantity}}]});
            exchange.write(reply.to_string().as_bytes()).await.unwrap();
        }
    });
    let a = schema
        .invoke(
            &native,
            request.clone(),
            StructuredStrategy::RequireNative,
            1,
        )
        .await?;
    let b = schema
        .invoke(&tool, request, StructuredStrategy::Tool, 2)
        .await?;
    assert_eq!(
        a,
        Order {
            id: "A-3".into(),
            quantity: 2
        }
    );
    assert_eq!(a, b);
    println!("both typed records = {a:?}");
    server.await?;
    Ok(())
}
