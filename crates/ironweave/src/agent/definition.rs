//! A host-owned factory bound to a named and versioned agent graph.
use super::*;
use ironweave_runtime::{Checkpoint, CheckpointStore, GraphVersion, RecoveryError, ThreadKey};
use serde::{Deserialize, Serialize};
mod decision;
mod run;
pub use run::{DurableAgentOutcome, DurableAgentRun};

type Factory = dyn Fn(&ModelId) -> Result<Agent, AgentError> + Send + Sync;

#[derive(Clone)]
pub struct AgentDefinition {
    name: String,
    version: String,
    graph: GraphVersion,
    bind: Arc<Factory>,
    review_tools: Option<Arc<dyn Fn() -> Result<ToolRegistry, AgentError> + Send + Sync>>,
}

#[derive(Serialize, Deserialize)]
struct Template {
    model: String,
    options: ModelOptions,
}

impl Template {
    pub(super) fn save(request: &ModelRequest) -> Value {
        let mut options = request.options.clone();
        options.tools.clear();
        json!(Self {
            model: request.model.as_str().into(),
            options
        })
    }

    fn request(cp: &Checkpoint) -> Result<ModelRequest, AgentError> {
        let value = cp.state.get("request").ok_or(RecoveryError::Incompatible)?;
        let template: Self =
            serde_json::from_value(value.clone()).map_err(|_| RecoveryError::Incompatible)?;
        Ok(ModelRequest {
            model: ModelId::from_config(Some(&template.model))?,
            options: template.options,
            messages: Vec::new(),
        })
    }
}

pub(super) fn save_template(request: &ModelRequest) -> Value {
    Template::save(request)
}

impl AgentDefinition {
    /// Resolve each saved model reference to this host's adapter, tools and policies.
    pub fn new(
        name: &str,
        version: &str,
        schema: &str,
        bind: impl Fn(&ModelId) -> Result<Agent, AgentError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            graph: GraphVersion::new(format!("agent:{}", json!([name, version])), schema),
            bind: Arc::new(bind),
            review_tools: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn graph_version(&self) -> &GraphVersion {
        &self.graph
    }

    pub async fn inspect<S: CheckpointStore>(
        &self,
        store: &S,
        key: &ThreadKey,
        run: &str,
    ) -> Result<Checkpoint, AgentError> {
        let cp = store.resume(key, &self.graph).await?;
        if cp.run != run {
            return Err(RecoveryError::Conflict.into());
        }
        Ok(cp)
    }

    /// Create a new thread, or reopen the same run at its last committed revision.
    pub async fn start<S: CheckpointStore + 'static>(
        &self,
        store: Arc<S>,
        key: ThreadKey,
        mut request: ModelRequest,
        config: AgentConfig,
    ) -> Result<DurableAgentRun<S>, AgentError> {
        if key.thread != config.identity.thread {
            return Err(RecoveryError::Conflict.into());
        }
        match self
            .inspect(store.as_ref(), &key, &config.identity.run)
            .await
        {
            Ok(cp) => return self.open(store, cp, config).await,
            Err(AgentError::Recovery(RecoveryError::Missing)) => {}
            Err(error) => return Err(error),
        }
        let agent = (self.bind)(&request.model)?;
        agent.prepare(&mut request, &config)?;
        let mut cp = Checkpoint::new_input(
            key.clone(),
            &config.identity.run,
            self.graph.clone(),
            vec!["model".into()],
        );
        cp.bookkeeping = Some(ironweave_runtime::AgentBookkeeping::V1(
            PolicyContext::new(&config, &request.options.tools).snapshot(),
        ));
        cp.parent = config.identity.parent.clone();
        cp.state = initial(&mut request);
        cp.state.insert("request".into(), Template::save(&request));
        store.compare_and_swap(&key, 0, &cp).await?;
        self.execute(store, cp, request, agent, config).await
    }

    pub async fn resume<S: CheckpointStore + 'static>(
        &self,
        store: Arc<S>,
        key: ThreadKey,
        config: AgentConfig,
    ) -> Result<DurableAgentRun<S>, AgentError> {
        if key.thread != config.identity.thread {
            return Err(RecoveryError::Conflict.into());
        }
        let cp = self
            .inspect(store.as_ref(), &key, &config.identity.run)
            .await?;
        self.open(store, cp, config).await
    }

    async fn open<S: CheckpointStore + 'static>(
        &self,
        store: Arc<S>,
        cp: Checkpoint,
        config: AgentConfig,
    ) -> Result<DurableAgentRun<S>, AgentError> {
        let mut request = Template::request(&cp)?;
        let agent = (self.bind)(&request.model)?;
        if let Some(outcome) = DurableAgentOutcome::read(&cp)? {
            return Ok(DurableAgentRun::parked(outcome));
        }
        agent.prepare(&mut request, &config)?;
        self.execute(store, cp, request, agent, config).await
    }

    async fn execute<S: CheckpointStore + 'static>(
        &self,
        store: Arc<S>,
        mut cp: Checkpoint,
        request: ModelRequest,
        agent: Agent,
        mut config: AgentConfig,
    ) -> Result<DurableAgentRun<S>, AgentError> {
        config.identity.parent.clone_from(&cp.parent);
        let limits = config.limits;
        let mut ctx = PolicyContext::new(&config, &request.options.tools);
        ctx.bind(store.clone(), &cp)?;
        let effective = Some(ironweave_runtime::AgentBookkeeping::V1(ctx.snapshot()));
        if cp.bookkeeping != effective {
            let mut next = cp.advance()?;
            next.bookkeeping = effective;
            store
                .compare_and_swap(&cp.owner, cp.revision, &next)
                .await?;
            cp = next;
        }
        let ctx = Arc::new(ctx);
        let session = durable_tools::Session {
            store: store.clone(),
            graph: self.graph.clone(),
        };
        let (graph, failure) =
            agent.compile(request, config, &self.graph, ctx, Some(Arc::new(session)))?;
        let (run, observer) = graph
            .resume_checkpoint_at(store.clone(), cp.owner.clone(), limits, &cp)
            .await?;
        Ok(DurableAgentRun::active(run, observer, store, cp, failure))
    }
}
