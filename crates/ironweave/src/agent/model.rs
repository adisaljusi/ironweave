use super::{AgentError, AgentOutcome};
use futures_util::StreamExt;
use ironweave_core::*;
use ironweave_runtime::{NodeContext, NodeOutput, Progress, State};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) async fn step(
    node: NodeContext<Value>,
    model: Arc<dyn ModelAdapter>,
    mut request: ModelRequest,
    budget: u64,
) -> Result<NodeOutput<Value>, AgentError> {
    let state = AgentOutcome::read(&node.state)?;
    if state.model_calls >= budget {
        return Err(AgentError::ModelCallBudget);
    }
    request.messages = state.messages;
    let mut fragments = BTreeMap::new();
    let response = if model.capabilities(&request.model)?.streaming {
        finish_stream(model.as_ref(), &request, &node.progress, &mut fragments).await?
    } else {
        invoke(model.as_ref(), &request).await?
    };
    let mut ids = BTreeSet::new();
    for block in &response.content {
        if let ContentBlock::ToolCall {
            call_id, arguments, ..
        } = block
        {
            if call_id.is_empty() || !ids.insert(call_id) {
                return Err(invalid("duplicate or empty tool call ID").into());
            }
            if let Some(fragment) = fragments.remove(call_id) {
                if serde_json::from_str::<Value>(&fragment).ok().as_ref() != Some(arguments) {
                    return Err(invalid("incomplete or inconsistent tool arguments").into());
                }
            }
        }
    }
    if !fragments.is_empty() {
        return Err(invalid("tool fragments without a completed call").into());
    }
    let next = if ids.is_empty() {
        vec![]
    } else {
        vec!["tools".into()]
    };
    request.messages.push(Message {
        role: Role::Assistant,
        content: response.content,
    });
    Ok(NodeOutput {
        writes: State::from([
            ("messages".into(), json!(request.messages)),
            ("model_calls".into(), json!(state.model_calls + 1)),
        ]),
        next,
    })
}

fn invalid(reason: &'static str) -> ModelError {
    ModelError::InvalidResponse { reason }
}
async fn finish_stream(
    model: &dyn ModelAdapter,
    request: &ModelRequest,
    progress: &Progress,
    fragments: &mut BTreeMap<String, String>,
) -> Result<ModelResponse, ModelError> {
    let mut stream = ironweave_core::stream(model, request)?;
    let mut response = None;
    let mut index_ids = BTreeMap::new();
    let mut call_indices = BTreeMap::new();
    while let Some(event) = stream.next().await {
        if response.is_some() {
            return Err(invalid("model event after completion"));
        }
        let data = match event? {
            ModelEvent::TextDelta {
                output_index,
                content_index,
                delta,
            } => {
                json!({"kind":"text_delta","output_index":output_index,"content_index":content_index,"delta":delta})
            }
            ModelEvent::RefusalDelta {
                output_index,
                content_index,
                delta,
            } => {
                json!({"kind":"refusal_delta","output_index":output_index,"content_index":content_index,"delta":delta})
            }
            ModelEvent::ToolArgumentsDelta {
                output_index,
                call_id,
                delta,
            } => {
                if index_ids
                    .insert(output_index, call_id.clone())
                    .is_some_and(|id| id != call_id)
                    || call_indices
                        .insert(call_id.clone(), output_index)
                        .is_some_and(|i| i != output_index)
                {
                    return Err(invalid("streamed tool call identity changed"));
                }
                fragments
                    .entry(call_id.clone())
                    .or_default()
                    .push_str(&delta);
                json!({"kind":"tool_arguments_delta","output_index":output_index,"call_id":call_id,"delta":delta})
            }
            ModelEvent::Completed(end) => {
                response = Some(end);
                continue;
            }
        };
        progress.emit(data);
    }
    response.ok_or_else(|| invalid("model stream ended before completion"))
}
