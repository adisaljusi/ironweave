//! Scoped, in-memory delegation over the graph-backed agent.
#![doc = include_str!("example.md")]
mod cancellation;
pub use cancellation::HarnessCancellation;
mod planning;
pub use planning::PlanningList;
mod specialist;
mod workspace;
pub use specialist::{Assignment, Specialist};
pub use workspace::Workspace;

use crate::{ContentBlock, Role, agent::*};
use futures_util::future::join_all;
use std::collections::BTreeMap;

/// Call allowances are reserved up front across all turns of a parent run.
/// Unused allowances remain assigned to their child, including after failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub model_calls: u64,
    pub tool_calls: u64,
}
impl Budget {
    pub const fn new(model_calls: u64, tool_calls: u64) -> Self {
        Self {
            model_calls,
            tool_calls,
        }
    }

    fn reserve(self, grant: Self) -> Result<Self, HarnessError> {
        Ok(Self {
            model_calls: self
                .model_calls
                .checked_sub(grant.model_calls)
                .ok_or(HarnessError::Budget)?,
            tool_calls: self
                .tool_calls
                .checked_sub(grant.tool_calls)
                .ok_or(HarnessError::Budget)?,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    #[error("parent run cancelled")]
    Cancelled,
    #[error("unknown specialist: {0}")]
    Specialist(String),
    #[error("no specialist selected for the next turn")]
    Handoff,
    #[error("instruction unavailable: {0}")]
    Instruction(String),
    #[error("child allocations exceed the parent's remaining budget")]
    Budget,
    #[error("child run IDs exhausted")]
    RunIds,
    #[error("child did not supply a text summary")]
    Summary,
    #[error(transparent)]
    Agent(#[from] AgentError),
}

/// The only child record merged into the parent. Tool results, state updates,
/// and prior model messages are private to the child graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildSummary {
    pub specialist: String,
    pub identity: RunIdentity,
    pub summary: String,
}

/// One parent invocation and its selected specialist for subsequent turns.
/// The host supplies a unique parent run ID and the configured specialist grants.
pub struct Harness {
    identity: RunIdentity,
    remaining: Budget,
    specialists: BTreeMap<String, Specialist>,
    selected: Option<String>,
    history: Vec<ChildSummary>,
    sequence: u64,
    limits: RunLimits,
    cancellation: HarnessCancellation,
}
impl Harness {
    pub fn new(
        identity: RunIdentity,
        budget: Budget,
        specialists: BTreeMap<String, Specialist>,
    ) -> Self {
        Self {
            identity,
            remaining: budget,
            specialists,
            selected: None,
            history: Vec::new(),
            sequence: 0,
            limits: RunLimits::default(),
            cancellation: HarnessCancellation::new(),
        }
    }
    /// All children inherit these graph limits, including the absolute deadline.
    #[must_use]
    pub fn with_limits(mut self, limits: RunLimits) -> Self {
        self.limits = limits;
        self
    }
    pub fn cancellation(&self) -> HarnessCancellation {
        self.cancellation.clone()
    }
    pub fn history(&self) -> &[ChildSummary] {
        &self.history
    }
    pub fn handoff(&mut self, name: &str) -> Result<(), HarnessError> {
        if !self.specialists.contains_key(name) {
            return Err(HarnessError::Specialist(name.into()));
        }
        self.selected = Some(name.into());
        Ok(())
    }

    pub fn next_turn(
        &mut self,
        input: &str,
        budget: Budget,
        instruction: Option<&str>,
    ) -> Result<Delegation<'_>, HarnessError> {
        let name = self.selected.as_deref().ok_or(HarnessError::Handoff)?;
        let mut assignment = Assignment::new(name, input, budget);
        assignment.instruction = instruction.map(str::to_owned);
        self.route([assignment])
    }

    /// Route explicit inputs in parallel. Each assignment starts a fresh agent
    /// graph. The parent commits summaries in assignment order when all succeed.
    pub fn route(
        &mut self,
        assignments: impl IntoIterator<Item = Assignment>,
    ) -> Result<Delegation<'_>, HarnessError> {
        if self.cancellation.active().is_none() {
            return Err(HarnessError::Cancelled);
        }
        let mut remaining = self.remaining;
        let mut sequence = self.sequence;
        let mut prepared = Vec::new();
        for assignment in assignments {
            let agent = self
                .specialists
                .get(&assignment.specialist)
                .ok_or_else(|| HarnessError::Specialist(assignment.specialist.clone()))?;
            remaining = remaining.reserve(assignment.budget)?;
            sequence = sequence.checked_add(1).ok_or(HarnessError::RunIds)?;
            let identity = RunIdentity {
                thread: self.identity.thread.clone(),
                run: format!("{}/child-{sequence}", self.identity.run),
                parent: Some(self.identity.run.clone()),
            };
            let mut config = AgentConfig::new(identity.clone(), agent.context.clone());
            config.limits = self.limits;
            config.model_call_budget = assignment.budget.model_calls;
            config.tool_call_budget = assignment.budget.tool_calls;
            let request = agent.request(&assignment)?;
            prepared.push((assignment.specialist, identity, agent, request, config));
        }
        // Serialize graph startup with cancellation so no child misses the signal.
        let mut state = self.cancellation.active();
        let active = state.as_mut().ok_or(HarnessError::Cancelled)?;
        active.clear();
        self.remaining = remaining;
        self.sequence = sequence;
        let children = prepared
            .into_iter()
            .map(|(name, identity, agent, request, config)| {
                let run = agent.agent.stream(request, config).map(|(run, _)| run);
                if let Ok(run) = &run {
                    active.push(run.cancellation());
                }
                (name, identity, run)
            })
            .collect();
        Ok(Delegation {
            children,
            cancellation: &self.cancellation,
            history: &mut self.history,
        })
    }
}

#[must_use = "wait for child summaries or cancel and join the runs"]
pub struct Delegation<'a> {
    cancellation: &'a HarnessCancellation,
    children: Vec<(String, RunIdentity, Result<AgentRun, AgentError>)>,
    history: &'a mut Vec<ChildSummary>,
}
impl Delegation<'_> {
    pub async fn wait(self) -> Result<Vec<ChildSummary>, HarnessError> {
        let results = join_all(self.children.into_iter().map(
            |(specialist, identity, run)| async move {
                let outcome = run?.wait().await?;
                let final_message = outcome
                    .messages
                    .last()
                    .filter(|m| m.role == Role::Assistant)
                    .ok_or(HarnessError::Summary)?;
                let summary: String = final_message
                    .content
                    .iter()
                    .filter_map(|block| {
                        if let ContentBlock::Text(text) = block {
                            Some(text.as_str())
                        } else {
                            None
                        }
                    })
                    .collect();
                if summary.is_empty() {
                    return Err(HarnessError::Summary);
                }
                Ok(ChildSummary {
                    specialist,
                    identity,
                    summary,
                })
            },
        ))
        .await;
        let mut state = self.cancellation.active();
        if let Some(active) = state.as_mut() {
            active.clear();
        }
        let results = results.into_iter().collect::<Result<Vec<_>, _>>()?;
        if state.is_none() {
            return Err(HarnessError::Cancelled);
        }
        self.history.extend_from_slice(&results);
        Ok(results)
    }
}
