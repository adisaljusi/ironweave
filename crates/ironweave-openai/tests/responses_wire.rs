mod support;

use futures_util::StreamExt;
use ironweave_core::{ContentBlock, ModelError, ModelEvent, ModelResponse, Usage, invoke, stream};
use ironweave_testkit::http::Loopback;
use serde_json::{Value, json};
use std::time::Duration;
use support::{BROKEN, BUFFERED, KEY, REFUSAL, SSE, adapter, receive, request};
use tokio::time::timeout;

#[tokio::test]
async fn ordered_response() {
    let server = Loopback::bind().await.unwrap();
    let model = adapter(&server);
    let request = request();
    let serve = async {
        let mut exchange = receive(&server, false).await;
        exchange.start(200, "application/json").await.unwrap();
        exchange.write(BUFFERED.as_bytes()).await.unwrap();
    };
    let ((), result) = tokio::join!(serve, invoke(&model, &request));
    let response = result.unwrap();
    assert_eq!(response.model.as_str(), "gpt-4.1-2025-04-14");
    assert_eq!(
        response.usage,
        Some(Usage {
            input_tokens: 41,
            output_tokens: 19
        })
    );
    let [text, first, hosted, second, extension] = response.content.as_slice() else {
        panic!("expected five ordered content blocks")
    };
    assert_eq!(text, &ContentBlock::text("Café order."));
    for (block, call_id, name) in [
        (first, "call_lookup", "lookup"),
        (second, "call_track", "track"),
    ] {
        assert_eq!(
            block,
            &ContentBlock::ToolCall {
                call_id: call_id.into(),
                name: name.into(),
                arguments: json!({"order":"A-104"})
            }
        );
    }
    assert!(
        matches!(hosted, ContentBlock::HostedTool {provider,kind,id,data} if provider == "openai" && kind == "web_search_call" && id == "ws_1" && data["action"]["query"] == "shipping")
    );
    assert!(
        matches!(extension, ContentBlock::ProviderExtension {provider,kind,data} if provider == "openai" && kind == "reasoning" && data["id"] == "rs_1")
    );
    let metadata = &response.provider_metadata["openai"];
    assert_eq!(
        metadata["item_ids"],
        json!(["msg_1", "fc_1", "ws_1", "fc_2", "rs_1"])
    );
    assert_eq!(
        metadata["usage_details"]["input_tokens_details"]["cached_tokens"],
        3
    );
    assert_eq!(
        metadata["usage_details"]["output_tokens_details"]["reasoning_tokens"],
        2
    );
    assert_eq!(metadata["metadata"]["scenario"], "order-support");
    let (release, gate) = tokio::sync::oneshot::channel();
    let serve = async {
        let mut exchange = receive(&server, true).await;
        exchange.start(200, "text/event-stream").await.unwrap();
        let wire = SSE.replace('\n', "\r\n");
        let boundary = wire.find("event: response.output_text.delta").unwrap();
        let (head, tail) = wire[boundary..].split_once("\r\n\r\n").unwrap();
        exchange.write(&wire.as_bytes()[..boundary]).await.unwrap();
        // Split a UTF-8 character between writes and put its event's CRLF in separate writes.
        let split = head.find('é').unwrap() + 1;
        exchange.write(&head.as_bytes()[..split]).await.unwrap();
        exchange.write(&head.as_bytes()[split..]).await.unwrap();
        exchange.write(b"\r\n\r").await.unwrap();
        exchange.write(b"\n").await.unwrap();
        timeout(Duration::from_secs(5), gate)
            .await
            .expect("first delta must precede release of terminal response")
            .unwrap();
        exchange.write(tail.as_bytes()).await.unwrap();
    };
    let consume = async {
        let mut events = stream(&model, &request).unwrap();
        assert_eq!(
            events.next().await.unwrap().unwrap(),
            ModelEvent::TextDelta {
                output_index: 0,
                content_index: 0,
                delta: "Café ".into()
            }
        );
        release.send(()).unwrap();
        assert_eq!(
            events.next().await.unwrap().unwrap(),
            ModelEvent::TextDelta {
                output_index: 0,
                content_index: 0,
                delta: "order.".into()
            }
        );
        for fragment in ["{\"order\":", "\"A-104\"}"] {
            for (output_index, call_id) in [(3, "call_track"), (1, "call_lookup")] {
                assert_eq!(
                    events.next().await.unwrap().unwrap(),
                    ModelEvent::ToolArgumentsDelta {
                        output_index,
                        call_id: call_id.into(),
                        delta: fragment.into()
                    }
                );
            }
        }
        assert_eq!(
            events.next().await.unwrap().unwrap(),
            ModelEvent::Completed(response)
        );
        assert!(events.next().await.is_none());
    };
    tokio::join!(serve, consume);
    println!(
        "observed first delta before final bytes, two correlated call IDs, hosted output, provider extension and usage; final response equals buffered response"
    );
}

async fn stream_reply(wire: &[u8]) -> Vec<Result<ModelEvent, ModelError>> {
    let server = Loopback::bind().await.unwrap();
    let model = adapter(&server);
    let request = request();
    let serve = async {
        let mut exchange = server.receive().await.unwrap();
        exchange.start(200, "text/event-stream").await.unwrap();
        exchange.write(wire).await.unwrap();
    };
    let consume = stream(&model, &request).unwrap().collect();
    let ((), events) = tokio::join!(serve, consume);
    events
}

async fn buffered_reply(status: u16, body: &str) -> Result<ModelResponse, ModelError> {
    let server = Loopback::bind().await.unwrap();
    let model = adapter(&server);
    let request = request();
    let serve = async {
        let mut exchange = server.receive().await.unwrap();
        exchange.start(status, "application/json").await.unwrap();
        exchange.write(body.as_bytes()).await.unwrap();
    };
    let ((), response) = tokio::join!(serve, invoke(&model, &request));
    response
}

#[tokio::test]
async fn broken_stream() {
    let events = stream_reply(BROKEN.as_bytes()).await;
    assert!(
        matches!(events.as_slice(),[Ok(ModelEvent::ToolArgumentsDelta {call_id, delta, ..}),Err(ModelError::InvalidResponse {..})] if call_id == "call_lookup" && delta == "{")
    );
    println!(
        "disconnect after one valid tool delta: terminal InvalidResponse, zero completed calls"
    );
    let malformed: &[&[u8]] = &[b"data: {\n\n", b"data: {\"type\":\"response.completed\"}\n", b"data: \xff\n\n",b"data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":1,\"item_id\":\"orphan\",\"delta\":\"{\"}\n\n"];
    for wire in malformed {
        assert!(matches!(
            stream_reply(wire).await.as_slice(),
            [Err(ModelError::InvalidResponse { .. })]
        ));
    }
    let response = buffered_reply(200, REFUSAL).await.unwrap();
    assert_eq!(
        response.content,
        [ContentBlock::Refusal(
            "Unable to provide this information.".into()
        )]
    );
    let refusal_data: Value = serde_json::from_str(REFUSAL).unwrap();
    let wire = format!(
        "\u{feff}: heartbeat\rdata: {{\"type\":\"response.refusal.delta\",\rdata: \"output_index\":0,\"content_index\":0,\"item_id\":\"msg_refusal\",\"delta\":\"Unable\"}}\r\rdata: {}\r\r",
        json!({"type":"response.completed","response":refusal_data})
    );
    assert!(
        matches!(stream_reply(wire.as_bytes()).await.as_slice(),[Ok(ModelEvent::RefusalDelta {delta,..}), Ok(ModelEvent::Completed(end))] if delta == "Unable" && end == &response)
    );
    let mut inconsistent: Value = serde_json::from_str(BUFFERED).unwrap();
    inconsistent["output"][1]["call_id"] = "different_call".into();
    let wire = format!(
        "{BROKEN}data: {}\n\n",
        json!({"type":"response.completed","response":inconsistent})
    );
    assert!(matches!(
        stream_reply(wire.as_bytes()).await.as_slice(),
        [
            Ok(ModelEvent::ToolArgumentsDelta { .. }),
            Err(ModelError::InvalidResponse { .. })
        ]
    ));
    let wrong_args = BUFFERED.replace(r#"{\"order\":\"A-104\"}"#, "{");
    assert!(matches!(
        buffered_reply(200, &wrong_args).await,
        Err(ModelError::InvalidResponse { .. })
    ));
    assert!(matches!(
        buffered_reply(200, KEY).await,
        Err(ModelError::InvalidResponse { .. })
    ));
    let limited = buffered_reply(429, KEY).await.unwrap_err();
    let unauthorized = buffered_reply(401, KEY).await.unwrap_err();
    assert!(matches!(limited, ModelError::RateLimited));
    assert!(matches!(
        unauthorized,
        ModelError::ProviderStatus { status: 401 }
    ));
    for error in [limited, unauthorized] {
        assert!(!format!("{error} {error:?}").contains(KEY));
    }
    for kind in ["response.failed", "response.incomplete", "error"] {
        let wire = format!("data: {}\n\n", json!({"type":kind,"message":KEY}));
        let events = stream_reply(wire.as_bytes()).await;
        assert!(matches!(
            events.as_slice(),
            [Err(ModelError::ProviderFailed)]
        ));
        assert!(!format!("{events:?}").contains(KEY));
    }
    let server = Loopback::bind().await.unwrap();
    let model = adapter(&server);
    assert!(!format!("{model:?}").contains(KEY));
    let mut unsupported = request();
    unsupported.messages[0].content = vec![ContentBlock::Refusal("refused".into())];
    assert!(matches!(
        invoke(&model, &unsupported).await,
        Err(ModelError::UnsupportedCapability { .. })
    ));
    let mut other_model = request();
    other_model.model = ironweave_core::ModelId::from_config(Some("other")).unwrap();
    assert!(matches!(
        stream(&model, &other_model),
        Err(ModelError::InvalidRequest { .. })
    ));
    let mut bad_options = request();
    bad_options
        .options
        .provider_options
        .insert("openai".into(), json!({"stream":false}));
    assert!(matches!(
        stream(&model, &bad_options),
        Err(ModelError::InvalidRequest { .. })
    ));
    let request = request();
    let ((), result) = tokio::join!(
        async {
            drop(server.receive().await.unwrap());
        },
        invoke(&model, &request)
    );
    assert!(matches!(result, Err(ModelError::Transport)));
    println!(
        "observed typed refusal and refusal delta, invalid protocol/arguments, 429, 401 and transport failure with redacted diagnostics"
    );
}
