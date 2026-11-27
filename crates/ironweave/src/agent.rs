//! Model and tool nodes compiled into the embedded graph executor.
pub(crate) mod model;
mod tools;
use crate::middleware::*;
use ironweave_core::*;
pub use ironweave_runtime::{
    EventKind, Observer, RunCancellation, RunIdentity, RunLimits, RunStatus,
};
use ironweave_runtime::{GraphBuilder, GraphError, Run, RunError, State};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub struct AgentConfig {
    pub identity: RunIdentity,
    pub diagnostics: Option<ironweave_runtime::DiagnosticSink>,
    pub context: ToolContext,
    pub limits: RunLimits,
    /// Shared across primary, retry, fallback, classification and summarization calls.
    pub model_call_budget: u64,
    /// Maximum dispatched tool calls across all steps and concurrent branches of this invocation.
    pub tool_call_budget: u64,
    /// Additional policies applied after policies registered on the agent.
    pub middleware: Vec<Arc<dyn Middleware>>,
}
impl AgentConfig {
    pub fn new(identity: RunIdentity, context: ToolContext) -> Self {
        Self {
            identity,
            context,
            limits: RunLimits::default(),
            diagnostics: None,
            model_call_budget: 32,
            tool_call_budget: u64::MAX,
            middleware: Vec::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    Tool(#[from] ToolError),
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error(transparent)]
    Run(#[from] RunError),
    #[error("model call budget exhausted")]
    ModelCallBudget,
    #[error("tool call budget exhausted")]
    ToolCallBudget,
    #[error(transparent)]
    Decision(#[from] crate::decisions::DecisionError),
    #[error("invalid agent state")]
    State,
    #[error("concurrent tool updates conflict on {0}")]
    UpdateConflict(String),
}
#[derive(Debug, PartialEq, Eq)]
pub struct AgentOutcome {
    pub messages: Vec<Message>,
    pub updates: BTreeMap<String, Value>,
    pub model_calls: u64,
}
impl AgentOutcome {
    fn read(state: &State<Value>) -> Result<Self, AgentError> {
        let read = |key: &str| state.get(key).cloned().ok_or(AgentError::State);
        Ok(Self {
            messages: serde_json::from_value(read("messages")?).map_err(|_| AgentError::State)?,
            updates: serde_json::from_value(read("updates")?).map_err(|_| AgentError::State)?,
            model_calls: read("model_calls")?.as_u64().ok_or(AgentError::State)?,
        })
    }
}

type Failure = Arc<Mutex<Option<AgentError>>>;
fn node_error(error: AgentError, failure: &Failure) -> RunError {
    let summary = RunError::Node(error.to_string());
    *failure.lock().expect("agent failure lock") = Some(error);
    summary
}
pub struct AgentRun {
    run: Run<Value>,
    failure: Failure,
}
impl AgentRun {
    pub fn cancellation(&self) -> RunCancellation {
        self.run.cancellation()
    }
    pub fn cancel(&self) {
        self.run.cancel()
    }
    pub async fn wait(self) -> Result<AgentOutcome, AgentError> {
        let end = self.run.wait().await;
        match end.status {
            RunStatus::Succeeded => AgentOutcome::read(&end.state),
            RunStatus::Failed(error @ RunError::Node(_)) => Err(self
                .failure
                .lock()
                .expect("agent failure lock")
                .take()
                .unwrap_or(AgentError::Run(error))),
            RunStatus::Failed(error) => Err(error.into()),
            RunStatus::Running => Err(AgentError::State),
        }
    }
}
pub struct Agent {
    model: Arc<dyn ModelAdapter>,
    tools: Arc<ToolRegistry>,
    middleware: Vec<Arc<dyn Middleware>>,
}
impl Agent {
    pub fn new(model: Arc<dyn ModelAdapter>, tools: ToolRegistry) -> Self {
        Self {
            model,
            tools: Arc::new(tools),
            middleware: Vec::new(),
        }
    }
    #[must_use]
    pub fn with_middleware(mut self, layer: Arc<dyn Middleware>) -> Self {
        self.middleware.push(layer);
        self
    }
    pub async fn invoke(
        &self,
        request: ModelRequest,
        config: AgentConfig,
    ) -> Result<AgentOutcome, AgentError> {
        self.stream(request, config)?.0.wait().await
    }
    /// The owning run cancels on drop. Dropping the observer only detaches it.
    pub fn stream(
        &self,
        mut request: ModelRequest,
        config: AgentConfig,
    ) -> Result<(AgentRun, Observer<Value>), AgentError> {
        if !request.options.tools.is_empty() {
            return Err(ModelError::InvalidRequest {
                reason: "agent tool declarations come from the registry",
            }
            .into());
        }
        request.options.tools = self.tools.definitions(&config.context);
        let initial = State::from([
            (
                "messages".into(),
                json!(std::mem::take(&mut request.messages)),
            ),
            ("model_calls".into(), json!(0)),
            ("updates".into(), json!({})),
        ]);
        let ctx = Arc::new(PolicyContext::new(&config, &request.options.tools));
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
        let mut plan = GraphBuilder::new("agent-v1", "conversation-v1");
        if let Some(sink) = config.diagnostics {
            plan.diagnostics(sink);
        }
        if !policies.is_empty() {
            let policies = policies.clone();
            let ctx = ctx.clone();
            plan.on_finish(move |status| {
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
                model::step(node, &run_model, &ctx, &policies)
                    .await
                    .map_err(|error| node_error(error, &failure))
            }
        })?;
        let tool_failure = failure.clone();
        plan.node("tools", ["model"], move |node| {
            let tools = registry.clone();
            let context = config.context.clone();
            let ctx = ctx.clone();
            let policies = policies.clone();
            let failure = tool_failure.clone();
            async move {
                tools::step(
                    node,
                    tools,
                    context,
                    config.limits.concurrency,
                    &ctx,
                    &policies,
                )
                .await
                .map_err(|error| node_error(error, &failure))
            }
        })?;
        let (run, observer) = plan
            .compile("model")?
            .start(config.identity, initial, config.limits);
        Ok((AgentRun { run, failure }, observer))
    }
}
