use super::*;
use ironweave_runtime::{AgentBookkeeping, Decision, Review};

impl AgentDefinition {
    /// Supply the same registered tool contracts independently of model or worker bindings.
    #[must_use]
    pub fn with_review_tools(
        mut self,
        build: impl Fn() -> Result<ToolRegistry, AgentError> + Send + Sync + 'static,
    ) -> Self {
        self.review_tools = Some(Arc::new(build));
        self
    }
    pub fn has_review_tools(&self) -> bool {
        self.review_tools.is_some()
    }

    /// Validate and construct the next revision for a host-owned control transaction.
    pub fn review_decision(
        &self,
        cp: &Checkpoint,
        config: &AgentConfig,
        review: &Review,
        decision: Decision,
    ) -> Result<Checkpoint, AgentError> {
        if cp.graph != self.graph {
            return Err(RecoveryError::Incompatible.into());
        }
        if cp.owner.thread != config.identity.thread
            || cp.run != config.identity.run
            || cp.interrupt.as_ref() != Some(review)
            || cp.revision != review.revision
            || cp.owner != review.owner
        {
            return Err(RecoveryError::Conflict.into());
        }
        if matches!(decision, Decision::Answer(_) | Decision::ExternalResult(_)) {
            return Err(RecoveryError::Invalid("expected a tool review decision".into()).into());
        }
        let registry = match &self.review_tools {
            Some(bind) => Arc::new(bind()?),
            None => (self.bind)(&Template::request(cp)?.model)?.tools,
        };
        let policy = PolicyContext::new(config, &registry.definitions(&config.context));
        policy.restore(cp)?;
        let call = &review.call;
        let provider_id = call
            .provider_call_id
            .as_deref()
            .ok_or(RecoveryError::Incompatible)?;
        policy.check_tool(&call.tool)?;
        let effective = match &decision {
            Decision::Edit(args) => args,
            _ => &call.arguments,
        };
        drop(registry.prepare(
            provider_id,
            &call.tool,
            effective.clone(),
            config.context.clone(),
        )?);
        let mut next = cp.decide(review, decision, |args| Ok(args.clone()))?;
        next.bookkeeping = Some(AgentBookkeeping::V1(policy.snapshot()));
        Ok(next)
    }

    pub async fn decide<S: CheckpointStore>(
        &self,
        store: &S,
        owner: &ThreadKey,
        config: &AgentConfig,
        review: &Review,
        decision: Decision,
    ) -> Result<Checkpoint, AgentError> {
        let cp = self.inspect(store, owner, &config.identity.run).await?;
        let next = self.review_decision(&cp, config, review, decision)?;
        store.compare_and_swap(owner, cp.revision, &next).await?;
        Ok(next)
    }
}
