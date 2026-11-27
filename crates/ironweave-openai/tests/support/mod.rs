use ironweave_core::{
    ContentBlock, ContentKind, Message, ModelCapabilities, ModelId, ModelOptions, ModelRequest,
    OutputSchema, Role, ToolDefinition,
};
use ironweave_openai::{OpenAiResponses, ResponsesConfig};
use ironweave_testkit::http::{Exchange, Loopback};
use serde_json::{Value, json};

pub const KEY: &str = "dummy-fixture-key";
pub const BUFFERED: &str = include_str!("../../../../fixtures/providers/openai/ordered.json");
pub const SSE: &str = include_str!("../../../../fixtures/providers/openai/ordered.sse");
pub const BROKEN: &str = include_str!("../../../../fixtures/providers/openai/disconnected.sse");
pub const REFUSAL: &str = include_str!("../../../../fixtures/providers/openai/refusal.json");

pub fn adapter(server: &Loopback) -> OpenAiResponses {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    OpenAiResponses::new(
        client,
        ResponsesConfig {
            endpoint: &format!("http://{}/v1/responses", server.address().unwrap()),
            api_key: KEY,
            model: ModelId::from_config(Some("gpt-4.1")).unwrap(),
            capabilities: ModelCapabilities {
                input_kinds: vec![
                    ContentKind::Text,
                    ContentKind::Image,
                    ContentKind::ToolCall,
                    ContentKind::ToolResult,
                    ContentKind::HostedTool,
                    ContentKind::ProviderExtension,
                ],
                streaming: true,
                tool_calling: true,
                structured_output: true,
            },
        },
    )
    .unwrap()
}

pub fn request() -> ModelRequest {
    let schema = json!({"type":"object","properties":{"order":{"type":"string"}},"required":["order"],"additionalProperties":false});
    let tools = [("lookup", "Look up an order"), ("track", "Track an order")]
        .into_iter()
        .map(|(name, description)| ToolDefinition {
            name: name.into(),
            description: description.into(),
            parameters: schema.clone(),
            strict: true,
        })
        .collect();
    let messages = vec![
        Message {
            role: Role::System,
            content: vec![ContentBlock::text("Use order records.")],
        },
        Message {
            role: Role::Assistant,
            content: vec![
                ContentBlock::text("Looking up the order."),
                ContentBlock::ToolCall {
                    call_id: "call_prior".into(),
                    name: "lookup".into(),
                    arguments: json!({"order":"A-104"}),
                },
            ],
        },
        Message {
            role: Role::Tool,
            content: vec![ContentBlock::ToolResult {
                call_id: "call_prior".into(),
                output: "found".into(),
            }],
        },
        Message {
            role: Role::User,
            content: vec![
                ContentBlock::text("Where is A-104?"),
                ContentBlock::Image {
                    media_type: "image/gif".into(),
                    data: include_bytes!("../../../../fixtures/providers/openai/pixel.gif")
                        .to_vec(),
                },
            ],
        },
    ];
    let options = ModelOptions {
        tools,
        output_schema: Some(OutputSchema {
            name: "order_status".into(),
            schema: json!({"type":"object","properties":{"status":{"type":"string"}},"required":["status"],"additionalProperties":false}),
            strict: true,
        }),
        max_output_tokens: Some(512),
        provider_options: [(
            "openai".into(),
            json!({"store":false,"tools":[{"type":"web_search"}]}),
        )]
        .into(),
    };
    ModelRequest {
        model: ModelId::from_config(Some("gpt-4.1")).unwrap(),
        messages,
        options,
    }
}

pub async fn receive(server: &Loopback, stream: bool) -> Exchange {
    let exchange = server.receive().await.unwrap();
    assert_eq!(exchange.request_line, "POST /v1/responses HTTP/1.1");
    assert_eq!(
        exchange.headers["authorization"],
        "Bearer dummy-fixture-key"
    );
    assert_eq!(exchange.headers["content-type"], "application/json");
    let mut expected: Value = serde_json::from_str(include_str!(
        "../../../../fixtures/providers/openai/request.json"
    ))
    .unwrap();
    expected["stream"] = stream.into();
    assert_eq!(
        serde_json::from_slice::<Value>(&exchange.body).unwrap(),
        expected
    );
    println!(
        "fixture observed {} on 127.0.0.1 with dummy auth, matching text/image, tool history, schemas, provider options and stream={stream}",
        exchange.request_line
    );
    exchange
}
