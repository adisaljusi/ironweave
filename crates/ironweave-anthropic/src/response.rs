use ironweave_core::{ContentBlock, ModelError, ModelId, ModelResponse, Usage};
use serde_json::{Value, json};

pub(crate) const fn invalid(reason: &'static str) -> ModelError {
    ModelError::InvalidResponse { reason }
}
pub(crate) fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str, ModelError> {
    value[key]
        .as_str()
        .ok_or_else(|| invalid("missing or invalid string field"))
}
pub(crate) fn finish(mut message: Value) -> Result<ModelResponse, ModelError> {
    if message["type"] != "message" || message["role"] != "assistant" {
        return Err(invalid("expected an assistant message"));
    }
    string(&message, "id")?;
    let model = ModelId::from_config(Some(string(&message, "model")?))
        .map_err(|_| invalid("empty response model"))?;
    let Value::Array(blocks) = message["content"].take() else {
        return Err(invalid("invalid message content"));
    };
    let stop = string(&message, "stop_reason")?;
    let mut content = Vec::with_capacity(blocks.len());
    let mut details = Vec::new();
    for (index, mut value) in blocks.into_iter().enumerate() {
        let kind = string(&value, "type")?;
        let block = match kind {
            "text" => {
                let text = string(&value, "text")?.to_owned();
                if let Some(fields) = extra_fields(value, &["type", "text"]) {
                    details.push(json!({"index":index,"fields":fields}));
                }
                ContentBlock::text(text)
            }
            "tool_use" if stop == "tool_use" => {
                let call_id = string(&value, "id")?.to_owned();
                let name = string(&value, "name")?.to_owned();
                if !value["input"].is_object() {
                    return Err(invalid("tool input must be an object"));
                }
                let arguments = value["input"].take();
                if let Some(fields) = extra_fields(value, &["type", "id", "name", "input"]) {
                    details.push(json!({"index":index,"fields":fields}));
                }
                ContentBlock::ToolCall {
                    call_id,
                    name,
                    arguments,
                }
            }
            "server_tool_use" => ContentBlock::HostedTool {
                provider: "anthropic".into(),
                kind: kind.into(),
                id: string(&value, "id")?.into(),
                data: value,
            },
            kind if kind.ends_with("_tool_result") => ContentBlock::HostedTool {
                provider: "anthropic".into(),
                kind: kind.into(),
                id: string(&value, "tool_use_id")?.into(),
                data: value,
            },
            _ => ContentBlock::ProviderExtension {
                provider: "anthropic".into(),
                kind: kind.into(),
                data: value,
            },
        };
        content.push(block);
    }
    if stop == "refusal" {
        let explanation = message["stop_details"]["explanation"]
            .as_str()
            .unwrap_or_default();
        content.push(ContentBlock::Refusal(explanation.to_owned()));
    }
    let usage = Usage {
        input_tokens: message["usage"]["input_tokens"]
            .as_u64()
            .ok_or_else(|| invalid("invalid input token count"))?,
        output_tokens: message["usage"]["output_tokens"]
            .as_u64()
            .ok_or_else(|| invalid("invalid output token count"))?,
    };
    let fields = message
        .as_object_mut()
        .ok_or_else(|| invalid("invalid message"))?;
    fields.remove("content");
    if !details.is_empty() {
        fields.insert("block_fields".into(), details.into());
    }
    Ok(ModelResponse {
        model,
        content,
        usage: Some(usage),
        provider_metadata: [("anthropic".into(), message)].into(),
    })
}

fn extra_fields(value: Value, normalized: &[&str]) -> Option<Value> {
    let Value::Object(mut fields) = value else {
        return None;
    };
    for key in normalized {
        fields.remove(*key);
    }
    (!fields.is_empty()).then(|| fields.into())
}
