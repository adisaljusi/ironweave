use super::*;
use std::fmt::Write;

#[tokio::test]
async fn partial_text_and_refusal_explanation_survive_both_wire_modes() {
    let server = Loopback::bind().await.unwrap();
    let model = anthropic(&server, model_contract::capabilities());
    let input = request();
    let details = json!({"type":"refusal","category":"other","explanation":"Unable to continue."});
    let mut body: Value = serde_json::from_str(FINAL).unwrap();
    body["stop_reason"] = "refusal".into();
    body["stop_details"] = details.clone();
    body["content"] = json!([{"type":"text","text":"Partial reply"}]);
    let buffered = body.to_string();
    let ((), result) = tokio::join!(
        reply(&server, "application/json", &buffered),
        invoke(&model, &input)
    );
    let response = result.unwrap();
    assert_eq!(
        response.content,
        [
            ContentBlock::text("Partial reply"),
            ContentBlock::Refusal("Unable to continue.".into())
        ]
    );
    assert_eq!(
        response.provider_metadata["anthropic"]["stop_details"],
        details
    );
    body["stop_reason"] = Value::Null;
    body["stop_details"] = Value::Null;
    body["content"] = json!([]);
    let frames = [
        json!({"type":"message_start","message":body}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Partial reply"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"refusal","stop_details":details},"usage":{"output_tokens":7}}),
        json!({"type":"message_stop"}),
    ];
    let mut wire = String::new();
    for frame in frames {
        write!(wire, "data: {frame}\n\n").unwrap();
    }
    let ((), events) = tokio::join!(
        reply(&server, "text/event-stream", &wire),
        stream(&model, &input).unwrap().collect::<Vec<_>>()
    );
    assert!(
        matches!(events.as_slice(), [Ok(ModelEvent::TextDelta{delta,..}),Ok(ModelEvent::Completed(end))] if delta=="Partial reply" && end==&response)
    );
    println!(
        "Buffered and streamed messages retain partial text, a typed refusal with the provider explanation, and native stop details."
    );
}

#[tokio::test]
async fn sends_image_and_schema_and_retains_native_details() {
    let server = Loopback::bind().await.unwrap();
    let mut caps = model_contract::capabilities();
    caps.input_kinds.push(ContentKind::Image);
    caps.structured_output = true;
    let model = anthropic(&server, caps);
    let mut input = request();
    input.messages[0].content.push(ContentBlock::Image {
        media_type: "image/gif".into(),
        data: include_bytes!("../../../../fixtures/providers/openai/pixel.gif").to_vec(),
    });
    let schema = json!({"type":"object","properties":{"order":{"type":"string"}},"required":["order"],"additionalProperties":false});
    input.options.output_schema = Some(OutputSchema {
        name: "order".into(),
        schema: schema.clone(),
        strict: true,
    });
    let serve = async {
        let mut exchange = server.receive().await.unwrap();
        let wire: Value = serde_json::from_slice(&exchange.body).unwrap();
        assert_eq!(
            wire["output_config"]["format"],
            json!({"type":"json_schema","schema":schema})
        );
        assert_eq!(
            wire["messages"][0]["content"][1],
            json!({"type":"image","source":{"type":"base64","media_type":"image/gif","data":"R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="}})
        );
        assert_eq!(wire["max_tokens"], 1024);
        let mut reply: Value = serde_json::from_str(FINAL).unwrap();
        reply["content"] = json!([{"type":"redacted_thinking","data":"opaque-fixture"},{"type":"text","text":"{\"order\":\"A-104\"}"}]);
        reply["usage"]["cache_read_input_tokens"] = 9.into();
        exchange.start(200, "application/json").await.unwrap();
        exchange.write(reply.to_string().as_bytes()).await.unwrap();
    };
    let ((), result) = tokio::join!(serve, invoke(&model, &input));
    let result = result.unwrap();
    assert!(
        matches!(&result.content[..],[ContentBlock::ProviderExtension{provider,kind,data}, ContentBlock::Text(s)] if provider=="anthropic" && kind=="redacted_thinking" && data["data"]=="opaque-fixture" && s=="{\"order\":\"A-104\"}")
    );
    assert_eq!(
        result.provider_metadata["anthropic"]["usage"]["cache_read_input_tokens"],
        9
    );
    println!(
        "The fixture accepted an image and schema and returned opaque native content and extended usage."
    );
}

#[tokio::test]
async fn tool_use_retains_provider_caller_metadata() {
    let server = Loopback::bind().await.unwrap();
    let model = anthropic(&server, model_contract::capabilities());
    let input = request();
    let mut body: Value = serde_json::from_str(FINAL).unwrap();
    body["stop_reason"] = "tool_use".into();
    body["content"] = json!([{"type":"tool_use","id":"toolu_1","name":"lookup","input":{"order":"A-104"},"caller":{"type":"direct"}}]);
    let wire = body.to_string();
    let ((), result) = tokio::join!(
        reply(&server, "application/json", &wire),
        invoke(&model, &input)
    );
    let response = result.unwrap();
    assert!(
        matches!(response.content.as_slice(),[ContentBlock::ToolCall{call_id,name,arguments}] if call_id=="toolu_1" && name=="lookup" && arguments==&json!({"order":"A-104"}))
    );
    assert_eq!(
        response.provider_metadata["anthropic"]["block_fields"],
        json!([{"index":0,"fields":{"caller":{"type":"direct"}}}])
    );
}

#[tokio::test]
async fn redirect_returns_provider_status_without_forwarding_the_key() {
    let server = Loopback::bind().await.unwrap();
    let model = anthropic(&server, model_contract::capabilities());
    assert!(!format!("{model:?}").contains("fixture-key"));
    let input = request();
    let serve = async {
        let mut exchange = server.receive().await.unwrap();
        let redirect = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{}/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            server.address().unwrap()
        );
        exchange.write(redirect.as_bytes()).await.unwrap();
    };
    let ((), result) = tokio::join!(
        serve,
        tokio::time::timeout(std::time::Duration::from_secs(5), invoke(&model, &input))
    );
    assert!(matches!(
        result,
        Ok(Err(ModelError::ProviderStatus { status: 307 }))
    ));
}
