//! Shared model and tool topology for ephemeral and checkpointed execution.
use super::*;
use ironweave_runtime::GraphBuilder;

impl Agent {
    pub(super) fn compile(
        &self,
        request: ModelRequest,
        config: AgentConfig,
        version: &ironweave_runtime::GraphVersion,
        ctx: Arc<PolicyContext>,
        durable_tools: Option<Arc<dyn durable_tools::ToolStep>>,
    ) -> Result<(ironweave_runtime::Graph<Value>, Failure), AgentError> {
        let policies: Arc<[Arc<dyn Middleware>]> = self
            .middleware
            .iter()
            .cloned()
            .chain(config.middleware)
            .collect();
        let run_model = Arc::new(Mutex::new(ModelCall {
            request,
            adapter: self.model.clone(),
        }));
        let registry = self.tools.clone();
        let failure = Failure::default();
        let model_failure = failure.clone();
        let mut plan = GraphBuilder::new(&version.graph, &version.schema);
        if let Some(sink) = config.diagnostics {
            plan.diagnostics(sink);
        }
        if !policies.is_empty() {
            let policies = policies.clone();
            let ctx = ctx.clone();
            let finish_failure = failure.clone();
            plan.on_finish(move |status| {
                let failure_status = finish_failure
                    .lock()
                    .expect("agent failure lock")
                    .as_ref()
                    .map(|err| RunStatus::Failed(RunError::Node(err.to_string())));
                let status = failure_status.as_ref().unwrap_or(status);
                for layer in policies.iter().rev() {
                    layer.after_run(&ctx, status);
                }
            });
        }
        let model_ctx = ctx.clone();
        let model_policies = policies.clone();
        plan.node("model", ["tools"], move |node| {
            let run_model = run_model.clone();
            let ctx = model_ctx.clone();
            let policies = model_policies.clone();
            let failure = model_failure.clone();
            async move {
                let durable = node.checkpoint.is_some();
                let result = model::step(node, &run_model, &ctx, &policies).await;
                finish_node(result, durable, &failure)
            }
        })?;
        let tool_failure = failure.clone();
        plan.node("tools", ["model", "tools"], move |node| {
            let durable_tools = durable_tools.clone();
            let tools = registry.clone();
            let context = config.context.clone();
            let ctx = ctx.clone();
            let policies = policies.clone();
            let failure = tool_failure.clone();
            async move {
                let durable = node.checkpoint.is_some();
                let result = if let Some(session) = durable_tools {
                    session.run(&node, &tools, &context, &ctx, &policies).await
                } else {
                    tools::step(
                        node,
                        tools,
                        context,
                        config.limits.concurrency,
                        &ctx,
                        &policies,
                    )
                    .await
                };
                finish_node(result, durable, &failure)
            }
        })?;
        Ok((plan.compile("model")?, failure))
    }
}

fn finish_node(
    result: Result<ironweave_runtime::NodeOutput<Value>, AgentError>,
    durable: bool,
    failure: &Failure,
) -> Result<ironweave_runtime::NodeOutput<Value>, RunError> {
    result.or_else(|error| {
        // Storage and fencing failures leave this revision recoverable by its owner.
        if durable && !matches!(error, AgentError::Recovery(_)) {
            let message = error.to_string();
            let _ = node_error(error, failure);
            Ok(ironweave_runtime::NodeOutput {
                writes: State::from([("agent_failure".into(), Value::String(message))]),
                next: Vec::new(),
            })
        } else {
            Err(node_error(error, failure))
        }
    })
}
