use ironweave_anthropic::{AnthropicMessages, MessagesConfig};
use ironweave_core::{ModelAdapter, ModelCapabilities, ModelId};
use ironweave_openai::{OpenAiResponses, ResponsesConfig};
use ironweave_testkit::{http::Loopback, model_contract};
use serde_json::{Value, json};

const MESSAGES: &str = include_str!("../../../fixtures/providers/anthropic/order.sse");
const FINAL: &str = include_str!("../../../fixtures/providers/anthropic/final.json");
const RESPONSES: &str = include_str!("../../../fixtures/providers/openai/ordered.sse");
const OPENAI_FINAL: &str =
    include_str!("../../ironweave-openai/tests/fixtures/contract-final.json");

fn anthropic(server: &Loopback, capabilities: ModelCapabilities) -> AnthropicMessages {
    AnthropicMessages::new(
        reqwest::Client::builder().no_proxy(),
        MessagesConfig {
            endpoint: &format!("http://{}/v1/messages", server.address().unwrap()),
            api_key: "fixture-key",
            model: ModelId::from_config(Some("claude-sonnet-4-5")).unwrap(),
            capabilities,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn two_protocols() {
    for ns in ["openai", "anthropic"] {
        let server = Loopback::bind().await.unwrap();
        let caps = model_contract::capabilities();
        let (adapter, model, hosted, events, answer): (Box<dyn ModelAdapter>, _, _, _, _) = if ns
            == "anthropic"
        {
            (
                Box::new(anthropic(&server, caps)),
                "claude-sonnet-4-5",
                json!({"name":"web_search","type":"web_search_20250305"}),
                MESSAGES,
                FINAL,
            )
        } else {
            (
                Box::new(
                    OpenAiResponses::new(
                        reqwest::Client::builder().no_proxy().build().unwrap(),
                        ResponsesConfig {
                            endpoint: &format!("http://{}/v1/responses", server.address().unwrap()),
                            api_key: "fixture-key",
                            model: ModelId::from_config(Some("gpt-4.1")).unwrap(),
                            capabilities: caps,
                        },
                    )
                    .unwrap(),
                ),
                "gpt-4.1",
                json!({"type":"web_search"}),
                RESPONSES,
                OPENAI_FINAL,
            )
        };
        let native = json!({"tools":[hosted.clone()]});
        let serve = async {
            for streaming in [true, false] {
                let mut exchange = server.receive().await.unwrap();
                let wire: Value = serde_json::from_slice(&exchange.body).unwrap();
                assert_eq!(wire["model"], model);
                assert_eq!(wire["stream"], streaming);
                let tools = wire["tools"].as_array().unwrap();
                assert_eq!(tools.len(), 3);
                assert_eq!(tools[2], hosted);
                assert_eq!(tools[0]["strict"], true);
                assert_eq!(tools[0]["name"], "lookup");
                if ns == "anthropic" {
                    assert_eq!(exchange.request_line, "POST /v1/messages HTTP/1.1");
                    assert_eq!(exchange.headers["x-api-key"], "fixture-key");
                    assert_eq!(exchange.headers["anthropic-version"], "2023-06-01");
                    assert_eq!(wire["max_tokens"], 512);
                    assert_eq!(wire["system"][0]["text"], "Use order records.");
                    assert_eq!(wire["messages"][0]["content"][0]["text"], "Where is A-104?");
                    assert_eq!(tools[0]["input_schema"]["required"], json!(["order"]));
                    if !streaming {
                        assert_eq!(
                            wire["messages"][1]["content"][2]["tool_use_id"],
                            "srv_shipping"
                        );
                        assert_eq!(wire["messages"][1]["content"][4]["id"], "toolu_track");
                        assert_eq!(
                            wire["messages"][2],
                            json!({"role":"user","content":[
                            {"type":"tool_result","tool_use_id":"toolu_lookup","content":"found"},
                            {"type":"tool_result","tool_use_id":"toolu_track","content":"shipped"}]})
                        );
                    }
                } else {
                    assert_eq!(exchange.request_line, "POST /v1/responses HTTP/1.1");
                    assert_eq!(exchange.headers["authorization"], "Bearer fixture-key");
                    assert_eq!(wire["max_output_tokens"], 512);
                    assert_eq!(wire["input"][1]["content"][0]["text"], "Where is A-104?");
                    assert_eq!(tools[0]["parameters"]["required"], json!(["order"]));
                    if !streaming {
                        let input = wire["input"].as_array().unwrap();
                        assert!(input.contains(&json!({"type":"function_call_output","call_id":"call_lookup","output":"found"})));
                        assert!(input.contains(&json!({"type":"function_call_output","call_id":"call_track","output":"shipped"})));
                    }
                }
                exchange
                    .start(
                        200,
                        if streaming {
                            "text/event-stream"
                        } else {
                            "application/json"
                        },
                    )
                    .await
                    .unwrap();
                exchange
                    .write(if streaming { events } else { answer }.as_bytes())
                    .await
                    .unwrap();
            }
        };
        let run = async {
            let response = model_contract::order_conversation(
                &*adapter,
                ModelId::from_config(Some(model)).unwrap(),
                (ns, native),
            )
            .await
            .unwrap();
            if ns == "anthropic" {
                assert_eq!(response.provider_metadata[ns]["stop_reason"], "end_turn");
            }
        };
        tokio::join!(run, serve);
        println!("{ns}: verified both wire requests and received A-104 shipped.");
    }
}

use futures_util::StreamExt;
use ironweave_core::{
    ContentBlock, ContentKind, Message, ModelError, ModelEvent, ModelRequest, OutputSchema, invoke,
    stream,
};

fn request() -> ModelRequest {
    ModelRequest {
        model: ModelId::from_config(Some("claude-sonnet-4-5")).unwrap(),
        messages: vec![Message::user("Where is A-104?")],
        options: Default::default(),
    }
}

async fn reply(server: &Loopback, kind: &str, body: &str) {
    let mut exchange = server.receive().await.unwrap();
    exchange.start(200, kind).await.unwrap();
    exchange.write(body.as_bytes()).await.unwrap();
}

#[tokio::test]
async fn unsupported_or_truncated() {
    let server = Loopback::bind().await.unwrap();
    let model = anthropic(&server, model_contract::capabilities());
    let mut input = request();
    input.messages[0].content.push(ContentBlock::Image {
        media_type: "image/png".into(),
        data: vec![1],
    });
    assert!(matches!(
        invoke(&model, &input).await,
        Err(ModelError::UnsupportedCapability {
            kind: ContentKind::Image
        })
    ));
    let mut input = request();
    input.options.output_schema = Some(OutputSchema {
        name: "order".into(),
        schema: json!({"type":"object"}),
        strict: true,
    });
    assert!(matches!(
        stream(&model, &input),
        Err(ModelError::UnsupportedOption {
            option: "output_schema"
        })
    ));
    println!("Unsupported image and schema requests returned typed capability failures.");

    let input = request();
    let truncated = include_str!("../../../fixtures/providers/anthropic/truncated.sse");
    let message_delta = "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":19}}\n\ndata: {\"type\":\"message_stop\"}\n\n";
    for (suffix, expected) in [
        ("", "stream ended before message_stop"),
        (
            message_delta,
            "message ended with an incomplete content block",
        ),
        (
            "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "malformed tool input JSON",
        ),
        ("data: {\n\n", "malformed SSE event JSON"),
    ] {
        let body = format!("{truncated}{suffix}");
        let ((), events) = tokio::join!(
            reply(&server, "text/event-stream", &body),
            stream(&model, &input).unwrap().collect::<Vec<_>>()
        );
        assert!(
            matches!(events.as_slice(),[Ok(ModelEvent::ToolArgumentsDelta{output_index:0,call_id,delta}),Err(ModelError::InvalidResponse{reason})] if call_id=="toolu_pending" && delta=="{\"order\":" && *reason==expected),
            "{events:?}"
        );
        println!("One call fragment, terminal {expected}, zero completions.");
    }
    let ((), bad) = tokio::join!(
        reply(&server, "application/json", "{"),
        invoke(&model, &input)
    );
    assert!(matches!(
        bad,
        Err(ModelError::InvalidResponse {
            reason: "malformed response JSON"
        })
    ));
    let refusal = include_str!("../../../fixtures/providers/anthropic/refusal.json");
    let ((), result) = tokio::join!(
        reply(&server, "application/json", refusal),
        invoke(&model, &input)
    );
    let response = result.unwrap();
    assert_eq!(response.content, [ContentBlock::Refusal(String::new())]);
    assert_eq!(
        response.provider_metadata["anthropic"]["stop_reason"],
        "refusal"
    );
    println!("Empty-content HTTP 200 refusal is distinct from malformed response JSON.");

    let mut start: Value = serde_json::from_str(refusal).unwrap();
    start["stop_reason"] = Value::Null;
    let wire = format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\n",
        json!({"type":"message_start","message":start}),
        json!({"type":"message_delta","delta":{"stop_reason":"refusal"},"usage":{"output_tokens":0}}),
        json!({"type":"message_stop"})
    );
    let ((), events) = tokio::join!(
        reply(&server, "text/event-stream", &wire),
        stream(&model, &input).unwrap().collect::<Vec<_>>()
    );
    assert!(matches!(events.as_slice(),[Ok(ModelEvent::Completed(end))] if end==&response));
    println!("The final streaming refusal equals the buffered refusal.");
}

#[path = "messages_wire/native.rs"]
mod native;
