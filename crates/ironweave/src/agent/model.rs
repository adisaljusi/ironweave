use super::{AgentError, AgentOutcome};
use crate::middleware::*;
use futures_util::StreamExt;
use ironweave_core::*;
use ironweave_runtime::{NodeContext, NodeOutput, Progress, State};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

pub(super) async fn step(
    node: NodeContext<Value>,
    run_model: &Mutex<ModelCall>,
    ctx: &PolicyContext,
    policies: &[Arc<dyn Middleware>],
) -> Result<NodeOutput<Value>, AgentError> {
    ctx.enter(node.step);
    let mut state = AgentOutcome::read(&node.state)?;
    let mut call = run_model.lock().expect("run model").clone();
    call.request.messages = state.messages.clone();
    if node.step == 1 {
        for layer in policies {
            ctx.apply_selection(&mut call.request);
            layer.before_run(ctx, &mut call).await?;
        }
        state.messages = call.request.messages.clone();
        let mut template = call.clone();
        template.request.messages.clear();
        *run_model.lock().expect("run model") = template;
    }
    for layer in policies {
        ctx.apply_selection(&mut call.request);
        layer.before_model(ctx, &mut call).await?;
    }
    let mut result = ModelNext {
        ctx,
        rest: policies,
        node: &node,
    }
    .run(call)
    .await;
    for layer in policies.iter().rev() {
        layer.after_model(ctx, &mut result);
    }
    let response = result?;
    let mut ids = BTreeSet::new();
    for block in &response.content {
        if let ContentBlock::ToolCall { call_id, .. } = block {
            if call_id.is_empty() || !ids.insert(call_id) {
                return Err(invalid("duplicate or empty tool call ID").into());
            }
        }
    }
    let next = if ids.is_empty() {
        vec![]
    } else {
        vec!["tools".into()]
    };
    state.messages.push(Message {
        role: Role::Assistant,
        content: response.content,
    });
    let mut writes = State::from([
        ("messages".into(), json!(state.messages)),
        ("model_calls".into(), json!(ctx.model_calls())),
    ]);
    if node.checkpoint.is_some() {
        writes.insert("model_turn".into(), json!(node.step));
        writes.insert("allowed_tools".into(), json!(ctx.snapshot().tools));
        let template = run_model.lock().expect("run model");
        writes.insert(
            "request".into(),
            super::definition::save_template(&template.request),
        );
    }
    Ok(NodeOutput { writes, next })
}

pub(crate) async fn invoke_once(
    node: &NodeContext<Value>,
    call: &ModelCall,
    attempt: u64,
) -> Result<ModelResponse, ModelError> {
    let mut timer = node
        .diagnostics
        .start(|| ironweave_runtime::Operation::Model {
            model: call.request.model.as_str().into(),
            usage: None,
        });
    let result = provider_response(node, call, attempt).await;
    if let Ok(response) = &result {
        timer.model_response(
            response.model.as_str(),
            response.usage.map(|u| (u.input_tokens, u.output_tokens)),
        );
    }
    timer.finish(if result.is_ok() {
        ironweave_runtime::OperationOutcome::Succeeded
    } else {
        ironweave_runtime::OperationOutcome::Failed
    });
    result
}
async fn provider_response(
    node: &NodeContext<Value>,
    call: &ModelCall,
    attempt: u64,
) -> Result<ModelResponse, ModelError> {
    let model = call.adapter.as_ref();
    let request = &call.request;
    let mut fragments = BTreeMap::new();
    let response = if model.capabilities(&request.model)?.streaming {
        finish_stream(model, request, &node.progress, attempt, &mut fragments).await?
    } else {
        invoke(model, request).await?
    };
    for block in &response.content {
        if let ContentBlock::ToolCall {
            call_id, arguments, ..
        } = block
        {
            if let Some(fragment) = fragments.remove(call_id) {
                if serde_json::from_str::<Value>(&fragment).ok().as_ref() != Some(arguments) {
                    return Err(invalid("incomplete or inconsistent tool arguments"));
                }
            }
        }
    }
    if !fragments.is_empty() {
        return Err(invalid("tool fragments without a completed call"));
    }
    Ok(response)
}

fn invalid(reason: &'static str) -> ModelError {
    ModelError::InvalidResponse { reason }
}
async fn finish_stream(
    model: &dyn ModelAdapter,
    request: &ModelRequest,
    progress: &Progress,
    attempt: u64,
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
                json!({"kind":"text_delta","attempt":attempt,"output_index":output_index,"content_index":content_index,"delta":delta})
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
