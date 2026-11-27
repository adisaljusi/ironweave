use base64::{Engine, engine::general_purpose::STANDARD};
use ironweave_core::{ContentBlock, Message, ModelError, ModelRequest, Role};
use serde_json::{Map, Value, json};

const fn invalid(reason: &'static str) -> ModelError {
    ModelError::InvalidRequest { reason }
}

pub(crate) fn encode(request: &ModelRequest, stream: bool) -> Result<Value, ModelError> {
    let opts = &request.options;
    let mut body = match opts.provider_options.get("anthropic") {
        Some(Value::Object(fields)) => fields.clone(),
        None => Map::new(),
        _ => return Err(invalid("Anthropic options must be an object")),
    };
    if ["model", "system", "messages", "stream", "max_tokens"]
        .iter()
        .any(|key| body.contains_key(*key))
    {
        return Err(invalid("Anthropic options conflict with portable fields"));
    }
    let mut tools = Vec::new();
    for tool in &opts.tools {
        let mut decl =
            json!({"name":tool.name,"description":tool.description,"input_schema":tool.parameters});
        if tool.strict {
            decl["strict"] = true.into();
        }
        tools.push(decl);
    }
    if let Some(native) = body.remove("tools") {
        let Value::Array(native) = native else {
            return Err(invalid("Anthropic tools must be an array"));
        };
        tools.extend(native);
    }
    if !tools.is_empty() {
        body.insert("tools".into(), tools.into());
    }
    if let Some(schema) = &opts.output_schema {
        let output = body
            .entry("output_config")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| invalid("output_config must be an object"))?;
        if output.contains_key("format") {
            return Err(invalid("output_config.format conflicts with output_schema"));
        }
        output.insert(
            "format".into(),
            json!({"type":"json_schema","schema":schema.schema}),
        );
    }
    let mut system = Vec::new();
    let mut messages = Vec::new();
    for message in &request.messages {
        let mut blocks = Vec::new();
        for block in &message.content {
            blocks.push(encode_block(message, block)?);
        }
        match message.role {
            Role::System if messages.is_empty() => system.extend(blocks),
            Role::System => return Err(invalid("system messages must precede conversation")),
            role => messages.push(
                json!({"role":if role==Role::Assistant{"assistant"}else{"user"},"content":blocks}),
            ),
        }
    }
    if !system.is_empty() {
        body.insert("system".into(), system.into());
    }
    body.insert("messages".into(), messages.into());
    body.insert("model".into(), request.model.as_str().into());
    body.insert("stream".into(), stream.into());
    body.insert(
        "max_tokens".into(),
        opts.max_output_tokens.unwrap_or(1024).into(),
    );
    Ok(body.into())
}

fn encode_block(message: &Message, block: &ContentBlock) -> Result<Value, ModelError> {
    let value = match block {
        ContentBlock::Text(text) if message.role != Role::Tool => {
            json!({"type":"text","text":text})
        }
        ContentBlock::Image { media_type, data } if message.role == Role::User => {
            if !matches!(
                media_type.as_str(),
                "image/jpeg" | "image/png" | "image/gif" | "image/webp"
            ) {
                return Err(invalid("unsupported Anthropic image media type"));
            }
            json!({"type":"image","source":{"type":"base64","media_type":media_type,"data":STANDARD.encode(data)}})
        }
        ContentBlock::ToolCall {
            call_id,
            name,
            arguments,
        } if message.role == Role::Assistant && arguments.is_object() => {
            json!({"type":"tool_use","id":call_id,"name":name,"input":arguments})
        }
        ContentBlock::ToolResult { call_id, output } if message.role == Role::Tool => {
            json!({"type":"tool_result","tool_use_id":call_id,"content":output})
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
        } if provider == "anthropic"
            && message.role == Role::Assistant
            && data["type"].as_str() == Some(kind) =>
        {
            data.clone()
        }
        _ => return Err(ModelError::UnsupportedCapability { kind: block.kind() }),
    };
    Ok(value)
}
