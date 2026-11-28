use super::{AgentError, AgentOutcome};
use crate::middleware::*;
use futures_util::{StreamExt, TryStreamExt, stream};
use ironweave_core::*;
use ironweave_runtime::{NodeContext, NodeOutput, State};
use serde_json::{Value, json};
use std::{collections::BTreeMap, num::NonZeroUsize, sync::Arc};

pub(super) async fn step(
    node: NodeContext<Value>,
    tools: Arc<ToolRegistry>,
    context: ToolContext,
    concurrency: NonZeroUsize,
    policy_ctx: &PolicyContext,
    policies: &[Arc<dyn Middleware>],
) -> Result<NodeOutput<Value>, AgentError> {
    policy_ctx.enter(node.step);
    let state = AgentOutcome::read(&node.state)?;
    let assistant = state.messages.last().ok_or(AgentError::State)?;
    let mut pending = Vec::new();
    for block in &assistant.content {
        if let ContentBlock::ToolCall {
            call_id,
            name,
            arguments,
        } = block
        {
            if tools.policy(name)?.review == ReviewPolicy::Required {
                return Err(ToolError::ApprovalRequired(name.clone()).into());
            }
            let progress = node.progress.clone();
            let id = call_id.clone();
            let ctx = context.with_progress(move |data| {
                progress.emit(json!({"kind":"tool_progress","call_id":id,"data":data}))
            });
            let dispatch = tools.prepare(call_id, name, arguments.clone(), ctx)?;
            policy_ctx.check_tool(name)?;
            let call = ToolCall {
                name,
                call_id,
                arguments,
            };
            let node = &node;
            let index = pending.len();
            pending.push(async move {
                let result = ToolNext {
                    ctx: policy_ctx,
                    rest: policies,
                    dispatch,
                    charged: false,
                    node,
                    call: &call,
                }
                .run()
                .await?;
                Ok::<_, AgentError>((index, call_id.clone(), result))
            });
        }
    }
    let mut results: Vec<_> = stream::iter(pending)
        .buffer_unordered(concurrency.get())
        .try_collect()
        .await?;
    results.sort_unstable_by_key(|(index, _, _)| *index);
    complete(
        state,
        results.into_iter().map(|(_, id, result)| (id, result)),
        policy_ctx,
        node.checkpoint.is_some(),
    )
}

pub(super) fn complete(
    mut state: AgentOutcome,
    results: impl IntoIterator<Item = (String, ToolOutput)>,
    policy_ctx: &PolicyContext,
    durable: bool,
) -> Result<NodeOutput<Value>, AgentError> {
    let mut updates = BTreeMap::new();
    for (call_id, result) in results {
        for (key, value) in result.updates {
            if updates.insert(key.clone(), value).is_some() {
                return Err(AgentError::UpdateConflict(key));
            }
        }
        state.messages.push(Message {
            role: Role::Tool,
            content: vec![ContentBlock::ToolResult {
                call_id,
                output: result.output,
            }],
        });
    }
    state.updates.extend(updates);
    let mut writes = State::from([
        ("messages".into(), json!(state.messages)),
        ("updates".into(), json!(state.updates)),
    ]);
    if durable {
        writes.insert("allowed_tools".into(), json!(policy_ctx.snapshot().tools));
    }
    Ok(NodeOutput {
        writes,
        next: vec!["model".into()],
    })
}
