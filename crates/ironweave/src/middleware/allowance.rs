use super::*;
use ironweave_runtime::{
    AgentAllowance, AgentBookkeeping, Checkpoint, CheckpointStore, Reservation, ReservationError,
    reserve_attempt,
};
use std::{
    collections::BTreeSet,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

type Reserve = dyn for<'a> Fn(u64, AgentAllowance, Reservation<'a>) -> PolicyFuture<'a, AgentAllowance>
    + Send
    + Sync;

/// One instance per invocation, shared by its nodes and middleware.
pub struct PolicyContext {
    identity: RunIdentity,
    allowance: Mutex<AgentAllowance>,
    step: AtomicU64,
    reserve: Option<Box<Reserve>>,
}

impl PolicyContext {
    pub(crate) fn new(config: &agent::AgentConfig, tools: &[ToolDefinition]) -> Self {
        Self {
            identity: config.identity.clone(),
            allowance: Mutex::new(AgentAllowance {
                tools: tools.iter().map(|t| t.name.clone()).collect(),
                model_budget: config.model_call_budget,
                tool_budget: config.tool_call_budget,
                model_calls: 0,
                tool_calls: 0,
            }),
            step: AtomicU64::new(0),
            reserve: None,
        }
    }

    pub(crate) fn bind<S: CheckpointStore + 'static>(
        &mut self,
        store: Arc<S>,
        cp: &Checkpoint,
    ) -> Result<(), AgentError> {
        self.restore(cp)?;
        let key = cp.owner.clone();
        let graph = cp.graph.clone();
        let run = cp.run.clone();
        self.reserve = Some(Box::new(move |step, grants, attempt| {
            let (store, key, graph, run) = (store.clone(), key.clone(), graph.clone(), run.clone());
            Box::pin(async move {
                reserve_attempt(store.as_ref(), &key, &run, &graph, step, &grants, attempt)
                    .await
                    .map_err(|e| match e {
                        ReservationError::Recovery(e) => e.into(),
                        ReservationError::ModelCallBudget => AgentError::ModelCallBudget,
                        ReservationError::ToolCallBudget => AgentError::ToolCallBudget,
                        ReservationError::Denied(name) => ToolError::Denied(name).into(),
                    })
            })
        }));
        Ok(())
    }

    pub(crate) fn restore(&self, cp: &Checkpoint) -> Result<(), AgentError> {
        let Some(AgentBookkeeping::V1(saved)) = &cp.bookkeeping else {
            return Err(ironweave_runtime::RecoveryError::Incompatible.into());
        };
        self.merge(saved);
        if let Some(names) = cp.state.get("allowed_tools") {
            let allowed: BTreeSet<String> =
                serde_json::from_value(names.clone()).map_err(|_| AgentError::State)?;
            self.retain_tools(|name| allowed.contains(name));
        }
        Ok(())
    }
    pub(crate) fn enter(&self, step: u64) {
        self.step.store(step, Ordering::Relaxed);
    }
    pub(crate) fn snapshot(&self) -> AgentAllowance {
        self.allowance.lock().expect("run allowance").clone()
    }
    fn merge(&self, saved: &AgentAllowance) {
        let mut a = self.allowance.lock().expect("run allowance");
        a.restrict(saved);
        a.tool_calls = a.tool_calls.max(saved.tool_calls);
        a.model_calls = a.model_calls.max(saved.model_calls);
    }
    pub fn identity(&self) -> &RunIdentity {
        &self.identity
    }
    /// Restrict all subsequent dispatches, including queued siblings.
    pub fn retain_tools(&self, mut keep: impl FnMut(&str) -> bool) {
        let mut retained = self.snapshot().tools;
        retained.retain(|name| keep(name));
        self.allowance
            .lock()
            .expect("run allowance")
            .tools
            .retain(|name| retained.contains(name));
    }
    pub fn model_calls(&self) -> u64 {
        self.allowance.lock().expect("run allowance").model_calls
    }
    pub(crate) async fn reserve_model(&self) -> Result<u64, AgentError> {
        if let Some(reserve) = &self.reserve {
            let saved = reserve(
                self.step.load(Ordering::Relaxed),
                self.snapshot(),
                Reservation::Model,
            )
            .await?;
            self.merge(&saved);
            Ok(saved.model_calls)
        } else {
            let mut a = self.allowance.lock().expect("run allowance");
            if a.model_calls >= a.model_budget {
                return Err(AgentError::ModelCallBudget);
            }
            a.model_calls += 1;
            Ok(a.model_calls)
        }
    }
    pub async fn decide(
        &self,
        model: &dyn DecisionModel,
        input: DecisionInput<'_>,
    ) -> Result<Decision, AgentError> {
        self.reserve_model().await?;
        Ok(decisions::decide(model, input).await?)
    }
    pub(crate) fn apply_selection(&self, request: &mut ModelRequest) {
        let mut allowance = self.allowance.lock().expect("run allowance");
        let offered: BTreeSet<_> = request
            .options
            .tools
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        allowance
            .tools
            .retain(|name| offered.contains(name.as_str()));
        request
            .options
            .tools
            .retain(|t| allowance.tools.contains(&t.name));
    }
    pub(crate) fn check_tool(&self, name: &str) -> Result<(), AgentError> {
        if self
            .allowance
            .lock()
            .expect("run allowance")
            .tools
            .contains(name)
        {
            Ok(())
        } else {
            Err(ToolError::Denied(name.into()).into())
        }
    }
    pub(crate) async fn reserve_tool(&self, name: &str) -> Result<(), AgentError> {
        if let Some(reserve) = &self.reserve {
            let saved = reserve(
                self.step.load(Ordering::Relaxed),
                self.snapshot(),
                Reservation::Tool(name),
            )
            .await?;
            self.merge(&saved);
        } else {
            let mut a = self.allowance.lock().expect("run allowance");
            if !a.tools.contains(name) {
                return Err(ToolError::Denied(name.into()).into());
            }
            if a.tool_calls >= a.tool_budget {
                return Err(AgentError::ToolCallBudget);
            }
            a.tool_calls += 1;
        }
        Ok(())
    }
}
