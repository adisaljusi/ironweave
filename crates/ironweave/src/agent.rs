//! Model and tool nodes compiled into the embedded graph executor.
mod model;
use futures_util::{StreamExt, TryStreamExt, stream};
use ironweave_core::*;
pub use ironweave_runtime::{EventKind, Observer, RunIdentity, RunLimits, RunStatus};
use ironweave_runtime::{GraphBuilder, GraphError, NodeContext, NodeOutput, Run, RunError, State};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    sync::{Arc, Mutex},
};

pub struct AgentConfig {
    pub identity: RunIdentity,
    pub context: ToolContext,
    pub limits: RunLimits,
    pub model_call_budget: u64,
}
impl AgentConfig {
    pub fn new(identity: RunIdentity, context: ToolContext) -> Self {
        Self {
            identity,
            context,
            limits: RunLimits::default(),
            model_call_budget: 32,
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
}
impl Agent {
    pub fn new(model: Arc<dyn ModelAdapter>, tools: ToolRegistry) -> Self {
        Self {
            model,
            tools: Arc::new(tools),
        }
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
        let model = self.model.clone();
        let registry = self.tools.clone();
        let failure = Failure::default();
        let model_failure = failure.clone();
        let mut plan = GraphBuilder::new("agent-v1", "conversation-v1");
        plan.node("model", ["tools"], move |node| {
            let model = model.clone();
            let request = request.clone();
            let failure = model_failure.clone();
            async move {
                model::step(node, model, request, config.model_call_budget)
                    .await
                    .map_err(|error| node_error(error, &failure))
            }
        })?;
        let tool_failure = failure.clone();
        plan.node("tools", ["model"], move |node| {
            let tools = registry.clone();
            let context = config.context.clone();
            let failure = tool_failure.clone();
            async move {
                tool_step(node, tools, context, config.limits.concurrency)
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

async fn tool_step(
    node: NodeContext<Value>,
    tools: Arc<ToolRegistry>,
    context: ToolContext,
    concurrency: NonZeroUsize,
) -> Result<NodeOutput<Value>, AgentError> {
    let mut state = AgentOutcome::read(&node.state)?;
    let assistant = state.messages.last().ok_or(AgentError::State)?;
    let mut pending = Vec::new();
    for block in &assistant.content {
        if let ContentBlock::ToolCall {
            call_id,
            name,
            arguments,
        } = block
        {
            let progress = node.progress.clone();
            let id = call_id.clone();
            let ctx = context.with_progress(move |data| {
                progress.emit(json!({"kind":"tool_progress","call_id":id,"data":data}))
            });
            let dispatch = tools.prepare(call_id, name, arguments.clone(), ctx)?;
            let id = call_id.clone();
            let progress = node.progress.clone();
            let index = pending.len();
            pending.push(async move {
                progress.emit(json!({"kind":"tool_started","call_id":id}));
                let result = dispatch().await?;
                progress.emit(json!({"kind":"tool_result","call_id":id,"output":result.output}));
                Ok::<_, ToolError>((index, id, result))
            });
        }
    }
    let mut results: Vec<_> = stream::iter(pending)
        .buffer_unordered(concurrency.get())
        .try_collect()
        .await?;
    results.sort_unstable_by_key(|(index, _, _)| *index);
    let mut updates = BTreeMap::new();
    for (_, call_id, result) in results {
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
    Ok(NodeOutput {
        writes: State::from([
            ("messages".into(), json!(state.messages)),
            ("updates".into(), json!(state.updates)),
        ]),
        next: vec!["model".into()],
    })
}
