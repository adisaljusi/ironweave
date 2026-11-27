use ironweave_core::{ContentBlock, ModelError, ModelId, ModelResponse, Usage};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub(crate) struct Response {
    id: String,
    model: String,
    status: String,
    output: Vec<Value>,
    usage: Option<WireUsage>,
    #[serde(default)]
    metadata: Value,
}

#[derive(Deserialize)]
struct WireUsage {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(flatten)]
    details: serde_json::Map<String, Value>,
}

pub(crate) const fn invalid(reason: &'static str) -> ModelError {
    ModelError::InvalidResponse { reason }
}

pub(crate) fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str, ModelError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("missing or invalid string field"))
}

impl Response {
    pub(crate) fn finish(self) -> Result<ModelResponse, ModelError> {
        match self.status.as_str() {
            "completed" => (),
            "failed" | "incomplete" | "cancelled" => return Err(ModelError::ProviderFailed),
            _ => return Err(invalid("expected a terminal response")),
        }
        let model =
            ModelId::from_config(Some(&self.model)).map_err(|_| invalid("empty response model"))?;
        let mut meta = json!({"id":self.id,"status":self.status,"metadata":self.metadata});
        let usage = self.usage.map(|u| {
            meta["usage_details"] = u.details.into();
            Usage {
                input_tokens: u.input_tokens,
                output_tokens: u.output_tokens,
            }
        });
        let mut content = Vec::new();
        let mut item_ids = Vec::new();
        for item in self.output {
            item_ids.push(item.get("id").cloned().unwrap_or(Value::Null));
            decode_item(item, &mut content)?;
        }
        meta["item_ids"] = item_ids.into();
        Ok(ModelResponse {
            model,
            usage,
            content,
            provider_metadata: [("openai".into(), meta)].into(),
        })
    }
}

fn decode_item(item: Value, content: &mut Vec<ContentBlock>) -> Result<(), ModelError> {
    let kind = string(&item, "type")?;
    let block = match kind {
        "message" => {
            let parts = item["content"]
                .as_array()
                .ok_or_else(|| invalid("invalid output message content"))?;
            for part in parts {
                content.push(match string(part, "type")? {
                    "output_text" => ContentBlock::text(string(part, "text")?),
                    "refusal" => ContentBlock::Refusal(string(part, "refusal")?.to_owned()),
                    kind => ContentBlock::ProviderExtension {
                        provider: "openai".into(),
                        kind: kind.to_owned(),
                        data: part.clone(),
                    },
                });
            }
            return Ok(());
        }
        "function_call" => {
            if matches!(item["status"].as_str(), Some(status) if status != "completed") {
                return Err(invalid("unfinished function call"));
            }
            ContentBlock::ToolCall {
                call_id: string(&item, "call_id")?.to_owned(),
                name: string(&item, "name")?.to_owned(),
                arguments: serde_json::from_str(string(&item, "arguments")?)
                    .map_err(|_| invalid("malformed function call arguments"))?,
            }
        }
        "web_search_call"
        | "file_search_call"
        | "code_interpreter_call"
        | "image_generation_call"
        | "mcp_call" => ContentBlock::HostedTool {
            provider: "openai".into(),
            kind: kind.to_owned(),
            id: string(&item, "id")?.to_owned(),
            data: item,
        },
        _ => ContentBlock::ProviderExtension {
            provider: "openai".into(),
            kind: kind.to_owned(),
            data: item,
        },
    };
    content.push(block);
    Ok(())
}
