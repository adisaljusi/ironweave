//! Resolve the committed turn's calls in proposal order against the checkpoint effect ledger.
use super::*;
use futures_util::future::BoxFuture;
use ironweave_runtime::{
    Checkpoint, CheckpointStore, Effect, GraphVersion, NodeContext, NodeOutput, ProposedCall,
    RecoveryError, drive_effect_for_run,
};

mod receiver;
use receiver::Receiver;

pub(super) trait ToolStep: Send + Sync {
    fn run<'a>(
        &'a self,
        node: &'a NodeContext<Value>,
        tools: &'a ToolRegistry,
        context: &'a ToolContext,
        policy: &'a PolicyContext,
        layers: &'a [Arc<dyn Middleware>],
    ) -> BoxFuture<'a, Result<NodeOutput<Value>, AgentError>>;
}

pub(super) struct Session<S> {
    pub(super) store: Arc<S>,
    pub(super) graph: GraphVersion,
}

impl<S: CheckpointStore> ToolStep for Session<S> {
    fn run<'a>(
        &'a self,
        node: &'a NodeContext<Value>,
        tools: &'a ToolRegistry,
        context: &'a ToolContext,
        policy: &'a PolicyContext,
        layers: &'a [Arc<dyn Middleware>],
    ) -> BoxFuture<'a, Result<NodeOutput<Value>, AgentError>> {
        Box::pin(async move {
            let key = node.checkpoint.as_ref().ok_or(AgentError::State)?;
            let mut cp = self.store.resume(key, &self.graph).await?;
            if cp.run != node.identity.run
                || cp.step.checked_add(1) != Some(node.step)
                || cp.state != *node.state
            {
                return Err(RecoveryError::Conflict.into());
            }
            policy.enter(node.step);
            let state = AgentOutcome::read(&node.state)?;
            // Earlier agent checkpoints route directly from a committed model step to tools.
            let turn = match node.state.get("model_turn") {
                Some(value) => value.as_u64().ok_or(AgentError::State)?,
                None => cp.step,
            };
            let message = state
                .messages
                .last()
                .filter(|m| m.role == Role::Assistant)
                .ok_or(AgentError::State)?;
            let mut proposals = Vec::new();
            for (index, block) in message.content.iter().enumerate() {
                let ContentBlock::ToolCall {
                    call_id,
                    name,
                    arguments,
                } = block
                else {
                    continue;
                };
                let id = json!([node.identity.run, turn, index, call_id]).to_string();
                if !cp.completed.contains_key(&id) {
                    let args = match cp.effects.get(&id) {
                        Some(Effect::Ready(call)) => &call.arguments,
                        Some(Effect::Dispatched(intent)) => &intent.call.arguments,
                        _ => arguments,
                    };
                    policy.check_tool(name)?;
                    drop(tools.prepare(call_id, name, args.clone(), context.clone())?);
                }
                let version = if cp.completed.contains_key(&id) || cp.effects.contains_key(&id) {
                    None
                } else {
                    tools
                        .policy(name)?
                        .resource_version
                        .as_ref()
                        .map(|version| version(arguments, context))
                        .transpose()?
                };
                proposals.push((id, call_id, name, arguments, version));
            }
            let mut results = Vec::new();
            for (id, provider_id, name, args, resource_version) in proposals {
                if let Some(output) = completed(&cp, &id)? {
                    results.push((provider_id.clone(), output));
                    continue;
                }
                policy.check_tool(name)?;
                let registration = tools.policy(name)?;
                if !cp.effects.contains_key(&id) {
                    let call = ProposedCall {
                        id: id.clone(),
                        provider_call_id: Some(provider_id.clone()),
                        tool: name.clone(),
                        arguments: args.clone(),
                        resource_version,
                    };
                    if registration.review == ReviewPolicy::Required {
                        node.request_review(call)?;
                        return Ok(NodeOutput {
                            writes: State::from([
                                ("model_turn".into(), json!(turn)),
                                ("allowed_tools".into(), json!(policy.snapshot().tools)),
                            ]),
                            next: vec!["tools".into()],
                        });
                    }
                    let mut next = cp.advance()?;
                    next.effects.insert(id.clone(), Effect::Ready(call));
                    self.store.compare_and_swap(key, cp.revision, &next).await?;
                }
                let grants = policy.snapshot();
                if !cp.charged_tools.contains(&id) && grants.tool_calls >= grants.tool_budget {
                    return Err(AgentError::ToolCallBudget);
                }
                let receiver = Receiver {
                    tools,
                    context,
                    policy,
                    layers,
                    node,
                    keyed: registration.retry == RetryCapability::Keyed,
                };
                cp = drive_effect_for_run(
                    self.store.as_ref(),
                    key,
                    &self.graph,
                    &node.identity.run,
                    &id,
                    &grants,
                    &receiver,
                )
                .await?;
                policy.restore(&cp)?;
                if let Some(review) = &cp.interrupt {
                    node.park_at_review(review.clone())?;
                    return Ok(NodeOutput::route(["tools"]));
                }
                if matches!(cp.effects.get(&id), Some(Effect::Reconcile(_))) {
                    return Ok(NodeOutput::route(["tools"]));
                }
                let output = completed(&cp, &id)?.ok_or(AgentError::State)?;
                results.push((provider_id.clone(), output));
            }
            tools::complete(state, results, policy, true)
        })
    }
}

fn completed(cp: &Checkpoint, id: &str) -> Result<Option<ToolOutput>, AgentError> {
    if let Some(Effect::Receipt { result, .. }) = cp.effects.get(id) {
        return serde_json::from_value(result.clone())
            .map(Some)
            .map_err(|_| AgentError::State);
    }
    if let Some(reason) = cp
        .completed
        .get(id)
        .and_then(|v| v.get("rejected"))
        .and_then(Value::as_str)
    {
        return Ok(Some(ToolOutput::new(format!("Rejected: {reason}"))));
    }
    Ok(None)
}
