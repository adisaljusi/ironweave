use base64::{Engine, engine::general_purpose::STANDARD};
use ironweave_core::{ContentBlock, Message, ModelError, ModelRequest, Role};
use serde_json::{Map, Value, json};

pub(crate) fn encode(request: &ModelRequest, stream: bool) -> Result<Value, ModelError> {
    let options = &request.options;
    let mut body = match options.provider_options.get("openai") {
        Some(Value::Object(fields)) => fields.clone(),
        None => Map::new(),
        _ => return Err(invalid("OpenAI options must be an object")),
    };
    if ["model", "input", "stream", "max_output_tokens"]
        .iter()
        .any(|key| body.contains_key(*key))
    {
        return Err(invalid(
            "OpenAI options conflict with portable request fields",
        ));
    }
    let mut tools: Vec<_> = options
        .tools
        .iter()
        .map(|tool| {
            json!({
                "type":"function", "name":tool.name, "description":tool.description,
                "parameters":tool.parameters, "strict":tool.strict,
            })
        })
        .collect();
    if let Some(hosted) = body.remove("tools") {
        let Value::Array(hosted) = hosted else {
            return Err(invalid("OpenAI tools must be an array"));
        };
        tools.extend(hosted);
    }
    if !tools.is_empty() {
        body.insert("tools".into(), tools.into());
    }
    if let Some(schema) = &options.output_schema {
        let text = body
            .entry("text")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| invalid("text must be an object"))?;
        if text.contains_key("format") {
            return Err(invalid("text.format conflicts with output schema"));
        }
        text.insert("format".into(), json!({"type":"json_schema", "name":schema.name,"schema":schema.schema,"strict":schema.strict}));
    }
    if let Some(limit) = options.max_output_tokens {
        body.insert("max_output_tokens".into(), limit.into());
    }
    let mut input = Vec::new();
    for message in &request.messages {
        encode_message(message, &mut input)?;
    }
    body.insert("input".into(), input.into());
    body.insert("model".into(), request.model.as_str().into());
    body.insert("stream".into(), stream.into());
    Ok(body.into())
}

fn invalid(reason: &'static str) -> ModelError {
    ModelError::InvalidRequest { reason }
}

fn encode_message(message: &Message, input: &mut Vec<Value>) -> Result<(), ModelError> {
    let role = match message.role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    };
    let mut parts = Vec::new();
    let flush = |parts: &mut Vec<Value>, input: &mut Vec<Value>| {
        if !parts.is_empty() {
            input.push(json!({"role": role, "content":std::mem::take(parts)}));
        }
    };
    for block in &message.content {
        let item = match block {
            ContentBlock::Text(text) if message.role != Role::Tool => {
                parts.push(json!({"type":"input_text","text":text}));
                continue;
            }
            ContentBlock::Image { media_type, data } if message.role == Role::User => {
                if !matches!(
                    media_type.as_str(),
                    "image/png" | "image/jpeg" | "image/webp" | "image/gif"
                ) {
                    return Err(invalid("unsupported OpenAI image media type"));
                }
                parts.push(json!({"type":"input_image","image_url":format!("data:{media_type};base64,{}", STANDARD.encode(data)),"detail":"auto"}));
                continue;
            }
            ContentBlock::ToolCall {
                call_id,
                name,
                arguments,
            } if message.role == Role::Assistant => {
                json!({"type":"function_call", "call_id":call_id, "name":name,"arguments":arguments.to_string()})
            }
            ContentBlock::ToolResult { call_id, output } if message.role == Role::Tool => {
                json!({"type":"function_call_output","call_id":call_id,"output":output})
            }
            ContentBlock::HostedTool {
                provider,
                kind,
                data,
                ..
            }
            | ContentBlock::ProviderExtension {
                provider,
                kind,
                data,
            } if provider == "openai"
                && message.role == Role::Assistant
                && data["type"].as_str() == Some(kind.as_str()) =>
            {
                data.clone()
            }
            _ => return Err(ModelError::UnsupportedCapability { kind: block.kind() }),
        };
        flush(&mut parts, input);
        input.push(item);
    }
    flush(&mut parts, input);
    Ok(())
}
