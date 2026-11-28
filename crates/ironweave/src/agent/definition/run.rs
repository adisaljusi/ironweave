use super::*;
use ironweave_runtime::{DurableRun, Effect, Intent, Review};
#[derive(Debug, PartialEq, Eq)]
pub enum DurableAgentOutcome {
    Completed(AgentOutcome),
    PendingApproval(Review),
    Reconciliation(Intent),
    /// The keyed receiver may have applied this intent. Calling resume retries it once.
    Retryable(Intent),
    Cancelled,
    Failed(String),
}

impl DurableAgentOutcome {
    pub(super) fn read(cp: &Checkpoint) -> Result<Option<Self>, AgentError> {
        if cp.cancelled {
            return Ok(Some(Self::Cancelled));
        }
        if let Some(review) = &cp.interrupt {
            return Ok(Some(Self::PendingApproval(review.clone())));
        }
        for effect in cp.effects.values() {
            if let Effect::Reconcile(intent) = effect {
                return Ok(Some(Self::Reconciliation(intent.clone())));
            }
        }
        if let Some(error) = cp.state.get("agent_failure").and_then(Value::as_str) {
            return Ok(Some(Self::Failed(error.into())));
        }
        if cp.next.is_empty() {
            return Ok(Some(Self::Completed(AgentOutcome::read(&cp.state)?)));
        }
        Ok(None)
    }
}

/// Execution and observation have independent lifetimes. A reopened parked run has no live observer.
pub struct DurableAgentRun<S>(RunState<S>);

enum RunState<S> {
    Active {
        run: DurableRun<S>,
        observer: Option<Observer<Value>>,
        store: Arc<S>,
        key: ThreadKey,
        identity: String,
        graph: GraphVersion,
        failure: Failure,
    },
    Parked(DurableAgentOutcome),
}

impl<S: CheckpointStore> DurableAgentRun<S> {
    pub(super) fn parked(outcome: DurableAgentOutcome) -> Self {
        Self(RunState::Parked(outcome))
    }
    pub(super) fn active(
        run: DurableRun<S>,
        observer: Observer<Value>,
        store: Arc<S>,
        cp: Checkpoint,
        failure: Failure,
    ) -> Self {
        Self(RunState::Active {
            run,
            observer: Some(observer),
            store,
            key: cp.owner,
            identity: cp.run,
            graph: cp.graph,
            failure,
        })
    }

    /// Atomically cancel an active run. Dropping its observer only detaches the viewer.
    pub async fn cancel(&self) -> Result<(), AgentError> {
        if let RunState::Active { run, .. } = &self.0 {
            run.cancel().await?;
        }
        Ok(())
    }
    pub fn observer(&mut self) -> Option<&mut Observer<Value>> {
        match &mut self.0 {
            RunState::Active { observer, .. } => observer.as_mut(),
            RunState::Parked(_) => None,
        }
    }
    pub fn take_observer(&mut self) -> Option<Observer<Value>> {
        match &mut self.0 {
            RunState::Active { observer, .. } => observer.take(),
            RunState::Parked(_) => None,
        }
    }
    pub async fn wait(self) -> Result<DurableAgentOutcome, AgentError> {
        self.wait_until(std::future::pending()).await
    }
    pub async fn wait_until(
        self,
        stop: impl Future<Output = ()>,
    ) -> Result<DurableAgentOutcome, AgentError> {
        match self.0 {
            RunState::Parked(outcome) => Ok(outcome),
            RunState::Active {
                run,
                store,
                key,
                identity,
                graph,
                failure,
                ..
            } => {
                let result = run.wait_until(stop).await;
                let cp = store.resume(&key, &graph).await?;
                if cp.run != identity {
                    return Err(RecoveryError::Conflict.into());
                }
                if let Some(outcome) = DurableAgentOutcome::read(&cp)? {
                    return Ok(outcome);
                }
                let lost_reply = matches!(
                    failure.lock().expect("agent failure lock").as_ref(),
                    Some(AgentError::Recovery(RecoveryError::Receiver(_)))
                );
                if lost_reply {
                    if let Some(intent) = cp.effects.values().find_map(|effect| match effect {
                        Effect::Dispatched(intent) if intent.keyed => Some(intent),
                        _ => None,
                    }) {
                        return Ok(DurableAgentOutcome::Retryable(intent.clone()));
                    }
                }
                match result.status {
                    RunStatus::Failed(error @ (RunError::Cancelled | RunError::Node(_))) => {
                        Err(error.into())
                    }
                    RunStatus::Failed(error) => {
                        if cp.step != result.step || cp.state != *result.state {
                            return Err(RecoveryError::Conflict.into());
                        }
                        let mut next = cp.advance()?;
                        let reason = error.to_string();
                        next.state.insert("agent_failure".into(), json!(reason));
                        next.next.clear();
                        store.compare_and_swap(&key, cp.revision, &next).await?;
                        Ok(DurableAgentOutcome::Failed(reason))
                    }
                    RunStatus::Succeeded | RunStatus::Running => Err(AgentError::State),
                }
            }
        }
    }
}
