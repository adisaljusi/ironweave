use crate::{CALL, FRAGMENT};
use ironweave::*;
use serde_json::json;
use std::{fs::OpenOptions, io::Write, path::PathBuf, time::Duration};

pub(crate) struct Script {
    dir: PathBuf,
    capabilities: ModelCapabilities,
}
impl Script {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            capabilities: ModelCapabilities {
                streaming: true,
                tool_calling: true,
                input_kinds: vec![
                    ContentKind::Text,
                    ContentKind::ToolCall,
                    ContentKind::ToolResult,
                ],
                ..ModelCapabilities::text_only()
            },
        }
    }
    fn log(&self, request: &ModelRequest) -> Result<(), ModelError> {
        let mut log = OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.dir.join("model.jsonl"))
            .map_err(|e| ModelError::Adapter(Box::new(e)))?;
        writeln!(
            log,
            "{}",
            json!({"model":request.model.as_str(),"messages":request.messages})
        )
        .map_err(|e| ModelError::Adapter(Box::new(e)))
    }
}
impl ModelAdapter for Script {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.capabilities)
    }
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            self.log(request)?;
            Err(ModelError::ProviderFailed)
        })
    }
    fn stream<'a>(&'a self, request: &'a ModelRequest) -> Result<ModelStream<'a>, ModelError> {
        self.log(request)?;
        if self.dir.join("provider-offline").exists() {
            return Err(ModelError::Transport);
        }
        let transient = self.dir.join("rate-limit-next");
        if transient.exists() {
            std::fs::rename(transient, self.dir.join("rate-limit-returned"))
                .map_err(|e| ModelError::Adapter(Box::new(e)))?;
            return Err(ModelError::RateLimited);
        }
        Ok(Box::pin(async_stream::try_stream! {
            yield ModelEvent::TextDelta {output_index:0,content_index:0,delta:FRAGMENT.into()};
            while !self.dir.join("complete-model").exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            yield ModelEvent::Completed(ModelResponse {
                model: request.model.clone(),
                content: vec![ContentBlock::text(FRAGMENT), ContentBlock::ToolCall {
                    call_id:CALL.into(), name:"reserve_stock".into(),
                    arguments:json!({"sku":"SKU-7","quantity":2}),
                }],
                usage:None,
                provider_metadata:Default::default()
            });
        }))
    }
}
