//! A shared two-turn order conversation for wire-level model qualification.
use std::collections::BTreeMap;

use futures_util::StreamExt;
use ironweave_core::{
    ContentBlock, ContentKind, Message, ModelAdapter, ModelCapabilities, ModelError, ModelEvent,
    ModelId, ModelOptions, ModelRequest, ModelResponse, Role, ToolDefinition, Usage, invoke,
    stream,
};
use serde_json::{Value, json};

/// Capabilities required by this order conversation.
pub fn capabilities() -> ModelCapabilities {
    ModelCapabilities {
        input_kinds: vec![
            ContentKind::Text,
            ContentKind::ToolCall,
            ContentKind::ToolResult,
            ContentKind::HostedTool,
            ContentKind::ProviderExtension,
        ],
        streaming: true,
        tool_calling: true,
        structured_output: false,
    }
}

/// Exercise a streamed tool request and send its actual calls and results into the next turn.
pub async fn order_conversation(
    model: &dyn ModelAdapter,
    model_id: ModelId,
    provider: (&str, Value),
) -> Result<ModelResponse, ModelError> {
    let parameters = json!({
        "type": "object", "properties": {"order": {"type":"string"}},
        "required": ["order"], "additionalProperties": false
    });
    let tools = ["lookup", "track"].map(|name| ToolDefinition {
        name: name.into(),
        description: format!("{name} an order"),
        strict: true,
        parameters: parameters.clone(),
    });
    let mut request = ModelRequest {
        model: model_id,
        messages: vec![
            Message {
                role: Role::System,
                content: vec![ContentBlock::text("Use order records.")],
            },
            Message::user("Where is A-104?"),
        ],
        options: ModelOptions {
            tools: tools.into(),
            max_output_tokens: Some(512),
            provider_options: [(provider.0.to_owned(), provider.1)].into(),
            ..Default::default()
        },
    };
    let (mut text, mut fragments, mut completed) = (
        String::new(),
        BTreeMap::<String, (usize, String)>::new(),
        None,
    );
    {
        let mut events = stream(model, &request)?;
        while let Some(event) = events.next().await {
            assert!(completed.is_none(), "event after completion");
            match event? {
                ModelEvent::TextDelta { delta, .. } => text.push_str(&delta),
                ModelEvent::ToolArgumentsDelta {
                    call_id,
                    output_index,
                    delta,
                } => {
                    let (index, args) = fragments
                        .entry(call_id)
                        .or_insert_with(|| (output_index, String::new()));
                    assert_eq!(*index, output_index);
                    args.push_str(&delta);
                }
                ModelEvent::Completed(response) => completed = Some(response),
                ModelEvent::RefusalDelta { .. } => panic!("unexpected refusal"),
            }
        }
    }
    let turn = completed.expect("tool request completion");
    assert_eq!(text, "Café order.");
    assert_eq!(turn.content.first(), Some(&ContentBlock::text(text)));
    assert_eq!(
        turn.usage,
        Some(Usage {
            input_tokens: 41,
            output_tokens: 19
        })
    );
    let mut results = Vec::new();
    let mut invoked = Vec::new();
    let mut hosted = Vec::new();
    for (index, block) in turn.content.iter().enumerate() {
        match block {
            ContentBlock::ToolCall {
                call_id,
                name,
                arguments,
            } => {
                assert_eq!(arguments, &json!({"order":"A-104"}));
                let (stream_index, raw) = fragments.remove(call_id).expect("correlated delta");
                assert_eq!(index, stream_index);
                assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), *arguments);
                invoked.push(name.as_str());
                results.push(ContentBlock::ToolResult {
                    call_id: call_id.clone(),
                    output: match name.as_str() {
                        "lookup" => "found",
                        "track" => "shipped",
                        _ => panic!("unexpected local tool"),
                    }
                    .into(),
                });
            }
            ContentBlock::HostedTool {
                provider: ns,
                id,
                kind,
                data,
            } => {
                assert_eq!(ns, provider.0);
                assert!(!id.is_empty());
                hosted.push((kind.as_str(), data));
            }
            _ => (),
        }
    }
    assert!(fragments.is_empty());
    assert_eq!(invoked, ["lookup", "track"]);
    match provider.0 {
        "openai" => assert!(
            matches!(hosted.as_slice(),[("web_search_call",v)] if v["action"]["query"]=="shipping")
        ),
        "anthropic" => assert!(
            matches!(hosted.as_slice(),[("server_tool_use",call),("web_search_tool_result",result)] if call["input"]["query"]=="shipping" && result["tool_use_id"]==call["id"] && result["content"][0]["title"]=="Shipping")
        ),
        other => panic!("no hosted fixture for {other}"),
    }
    println!(
        "{} streamed {} correlated local calls, {} inspectable hosted blocks, usage 41/19",
        provider.0,
        invoked.len(),
        hosted.len()
    );
    request.messages.push(Message {
        role: Role::Assistant,
        content: turn.content,
    });
    request.messages.push(Message {
        role: Role::Tool,
        content: results,
    });
    let answer = invoke(model, &request).await?;
    assert_eq!(answer.content, [ContentBlock::text("A-104 shipped.")]);
    assert_eq!(
        answer.usage,
        Some(Usage {
            input_tokens: 63,
            output_tokens: 7
        })
    );
    Ok(answer)
}
