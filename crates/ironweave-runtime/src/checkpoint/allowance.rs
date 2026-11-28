use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Persisted independently from the host-supplied agent state schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "version", content = "allowance", rename_all = "snake_case")]
pub enum AgentBookkeeping {
    V1(AgentAllowance),
}

/// Effective run-local limits and charges. Budgets are ceilings on total calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAllowance {
    pub tools: BTreeSet<String>,
    pub model_budget: u64,
    pub tool_budget: u64,
    pub model_calls: u64,
    pub tool_calls: u64,
}

/// One physical provider request or one logical tool invocation.
#[derive(Debug, Clone, Copy)]
pub enum Reservation<'a> {
    Model,
    Tool(&'a str),
}

#[derive(Debug, thiserror::Error)]
pub enum ReservationError {
    #[error("model call budget exhausted")]
    ModelCallBudget,
    #[error("tool call budget exhausted")]
    ToolCallBudget,
    #[error("tool access denied: {0}")]
    Denied(String),
    #[error(transparent)]
    Recovery(#[from] super::RecoveryError),
}

impl AgentAllowance {
    /// A host may narrow a budget or tool grant. Existing charges belong to the run.
    pub fn restrict(&mut self, grants: &Self) {
        self.tools.retain(|name| grants.tools.contains(name));
        self.model_budget = self.model_budget.min(grants.model_budget);
        self.tool_budget = self.tool_budget.min(grants.tool_budget);
    }

    pub(crate) fn charge(&mut self, attempt: Reservation<'_>) -> Result<(), ReservationError> {
        let spent = match attempt {
            Reservation::Model if self.model_calls >= self.model_budget => {
                return Err(ReservationError::ModelCallBudget);
            }
            Reservation::Model => &mut self.model_calls,
            Reservation::Tool(name) if !self.tools.contains(name) => {
                return Err(ReservationError::Denied(name.to_owned()));
            }
            Reservation::Tool(_) if self.tool_calls >= self.tool_budget => {
                return Err(ReservationError::ToolCallBudget);
            }
            Reservation::Tool(_) => &mut self.tool_calls,
        };
        // The budget check proves the current count is strictly below u64::MAX.
        *spent += 1;
        Ok(())
    }
}

/// Charge an external call before I/O at the one-based graph step. A racing reservation
/// rechecks the stored grants, counts, execution position and cancellation under CAS.
pub async fn reserve_attempt<S: super::CheckpointStore>(
    store: &S,
    owner: &super::ThreadKey,
    run: &str,
    graph: &super::GraphVersion,
    step: u64,
    grants: &AgentAllowance,
    attempt: Reservation<'_>,
) -> Result<AgentAllowance, ReservationError> {
    use super::RecoveryError;
    let mut current = store.resume(owner, graph).await?;
    loop {
        if current.run != run
            || current.step.checked_add(1) != Some(step)
            || current.cancelled
            || current.next.is_empty()
            || current.interrupt.is_some()
            || current
                .effects
                .values()
                .any(|effect| matches!(effect, crate::Effect::Reconcile(_)))
        {
            return Err(RecoveryError::Conflict.into());
        }
        let mut next = current.advance()?;
        let Some(AgentBookkeeping::V1(allowance)) = next.bookkeeping.as_mut() else {
            return Err(RecoveryError::Incompatible.into());
        };
        allowance.restrict(grants);
        let result = allowance.charge(attempt).map(|()| allowance.clone());
        if result.is_err() && next.bookkeeping == current.bookkeeping {
            return result;
        }
        match store.compare_and_swap(owner, current.revision, &next).await {
            Ok(()) => return result,
            Err(RecoveryError::Conflict) => {
                let latest = store.resume(owner, graph).await?;
                if latest.revision <= current.revision {
                    return Err(RecoveryError::Conflict.into());
                }
                current = latest;
            }
            Err(error) => return Err(error.into()),
        }
    }
}
