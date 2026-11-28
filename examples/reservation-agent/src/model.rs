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
    async fn follow_up(&self, request: &ModelRequest) -> Result<Vec<ContentBlock>, ModelError> {
        let adapter_error = |error: sqlx::Error| ModelError::Adapter(Box::new(error));
        let ledger = crate::receiver::Receiver::open(&self.dir)
            .await
            .map_err(adapter_error)?
            .audit()
            .await
            .map_err(adapter_error)?;
        let results: Vec<_> = request
            .messages
            .iter()
            .filter(|m| m.role == Role::Tool)
            .collect();
        let valid = results.len() == ledger.reservations.len()
            && results
                .iter()
                .zip(&ledger.reservations)
                .all(|(message, reservation)| {
                    matches!(
                        message.content.as_slice(),
                        [ContentBlock::ToolResult { call_id, output }]
                            if call_id == CALL && output == &reservation.receipt
                    )
                });
        if !valid {
            return Err(ModelError::InvalidRequest {
                reason: "expected one correlated result per receiver receipt",
            });
        }
        if results.len() == 1 && self.dir.join("reuse-provider-id").exists() {
            return Ok(vec![proposal(CALL, json!(1))]);
        }
        let last = ledger
            .reservations
            .last()
            .ok_or(ModelError::InvalidRequest {
                reason: "missing reservation",
            })?;
        Ok(vec![ContentBlock::text(format!(
            "Reserved stock: {}",
            last.receipt
        ))])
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
            if request.messages.last().is_some_and(|m| m.role == Role::Tool) {
                let content = self.follow_up(request).await?;
                yield completion(request, content);
                return;
            }
            if self.dir.join("hold-fragment").exists() {
                while !self.dir.join("release-fragment").exists() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
            yield ModelEvent::TextDelta {
                output_index: 0,
                content_index: 0,
                delta: FRAGMENT.into(),
            };
            let mut committed_text = FRAGMENT.to_owned();
            if self.dir.join("probe-output").exists() {
                while !self.dir.join("next-text").exists() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let probe = format!("{}€END", "x".repeat(4095));
                committed_text.push_str(&probe);
                yield ModelEvent::TextDelta { output_index:0,content_index:0,delta:probe };
                while !self.dir.join("burst").exists() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                for _ in 0..2048 {
                    committed_text.push('b');
                    yield ModelEvent::TextDelta { output_index:0,content_index:0,delta:"b".into() };
                }
            }
            while !self.dir.join("complete-model").exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let mut content = vec![ContentBlock::text(committed_text), proposal(CALL, json!(2))];
            if self.dir.join("invalid-sibling").exists() {
                content.push(proposal("also-requested", json!("two")));
            } else if self.dir.join("second-sibling").exists() {
                content.push(proposal("also-requested", json!(1)));
            } else if self.dir.join("availability-sibling").exists() {
                content.push(ContentBlock::ToolCall {
                    name: "available_stock".into(),
                    call_id: "stock-check".into(),
                    arguments: json!({"sku":"SKU-7","quantity":1}),
                });
            }
            yield completion(request, content);
        }))
    }
}

fn proposal(id: &str, quantity: serde_json::Value) -> ContentBlock {
    ContentBlock::ToolCall {
        call_id: id.into(),
        name: "reserve_stock".into(),
        arguments: json!({"sku":"SKU-7","quantity":quantity}),
    }
}
fn completion(request: &ModelRequest, content: Vec<ContentBlock>) -> ModelEvent {
    ModelEvent::Completed(ModelResponse {
        model: request.model.clone(),
        content,
        usage: None,
        provider_metadata: Default::default(),
    })
}
