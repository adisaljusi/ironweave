use crate::{events::Current, *};
use std::{
    collections::BTreeMap,
    future::{Future, pending},
    num::NonZeroUsize,
    pin::Pin,
    sync::{Arc, Mutex},
};
use tokio::{
    sync::{broadcast, watch},
    task::{JoinHandle, JoinSet},
    time::{Instant, sleep_until},
};

#[derive(Clone, Copy, Debug)]
pub struct RunLimits {
    pub concurrency: NonZeroUsize,
    pub steps: u64,
    pub deadline: Option<Instant>,
    pub event_capacity: NonZeroUsize,
}
impl Default for RunLimits {
    fn default() -> Self {
        Self {
            concurrency: NonZeroUsize::MIN,
            steps: 128,
            deadline: None,
            event_capacity: NonZeroUsize::new(64).unwrap(),
        }
    }
}

/// A cloneable signal that can cancel a graph while its owner awaits completion.
#[derive(Clone)]
pub struct RunCancellation(watch::Sender<bool>);
impl RunCancellation {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }
}

/// Owning handle. Dropping it requests cancellation. Await `wait` to join all owned work.
pub struct Run<V> {
    current: Current<V>,
    stop: RunCancellation,
    task: JoinHandle<()>,
}
impl<V: Clone> Run<V> {
    pub fn cancel(&self) {
        self.stop.cancel();
    }
    pub fn cancellation(&self) -> RunCancellation {
        self.stop.clone()
    }
    pub(crate) async fn wait_until(self, stop: impl Future<Output = ()>) -> Snapshot<V> {
        let signal = self.cancellation();
        let completion = self.wait();
        tokio::pin!(completion);
        tokio::select! {
            result=&mut completion=>result,
            ()=stop=>{signal.cancel(); completion.await}
        }
    }
    pub fn snapshot(&self) -> Snapshot<V> {
        self.current.lock().expect("snapshot lock").clone()
    }
    pub async fn wait(mut self) -> Snapshot<V> {
        (&mut self.task)
            .await
            .expect("graph supervisor terminated unexpectedly");
        self.snapshot()
    }
}
impl<V> Drop for Run<V> {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

pub(crate) enum CommitOutcome {
    Continue,
    Park,
    AlreadyParked,
}
pub(crate) struct StepCommit<V> {
    pub review: Option<graph::StepReview>,
    pub step: u64,
    pub previous: Arc<State<V>>,
    pub nodes: Vec<String>,
    pub state: State<V>,
    pub targets: Vec<String>,
}
pub(crate) type CommitHook<V> = Box<
    dyn Fn(StepCommit<V>) -> Pin<Box<dyn Future<Output = Result<CommitOutcome, RunError>> + Send>>
        + Send
        + Sync,
>;

struct Execution<V> {
    diagnostics: DiagnosticScope,
    commit: Option<(ThreadKey, CommitHook<V>)>,
    plan: Arc<GraphBuilder<V>>,
    current: Current<V>,
    events: broadcast::Sender<Event<V>>,
    limits: RunLimits,
    stop: watch::Receiver<bool>,
}
impl<V: StateValue> Graph<V> {
    /// Start on the current Tokio runtime. Dropping the observer detaches it from the run.
    pub fn start(
        &self,
        identity: RunIdentity,
        state: State<V>,
        limits: RunLimits,
    ) -> (Run<V>, Observer<V>) {
        self.start_at(identity, state, limits, (0, vec![self.entry.clone()]), None)
    }

    pub(crate) fn start_at(
        &self,
        identity: RunIdentity,
        state: State<V>,
        limits: RunLimits,
        position: (u64, Vec<String>),
        commit: Option<(ThreadKey, CommitHook<V>)>,
    ) -> (Run<V>, Observer<V>) {
        let (tx, rx) = broadcast::channel(limits.event_capacity.get());
        let (stop, stop_rx) = watch::channel(false);
        let run_timer = OperationTimer::run(self.plan.diagnostics.as_ref(), &identity);
        let current = Arc::new(Mutex::new(Snapshot {
            identity,
            graph_revision: self.plan.graph_revision.clone(),
            schema_revision: self.plan.schema_revision.clone(),
            state: Arc::new(state),
            step: position.0,
            sequence: 0,
            status: RunStatus::Running,
        }));
        let execution = Execution {
            diagnostics: run_timer.scope(),
            commit,
            plan: self.plan.clone(),
            current: current.clone(),
            events: tx,
            limits,
            stop: stop_rx,
        };
        let task = tokio::spawn(async move {
            let outcome = execution.drive(position.1).await;
            let mut status = match outcome {
                Ok(()) => RunStatus::Succeeded,
                Err(e) => RunStatus::Failed(e),
            };
            if let Some(finish) = &execution.plan.finish {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| finish(&status)))
                    .is_err()
                {
                    status = RunStatus::Failed(RunError::Worker("terminal hook panicked".into()));
                }
            }
            let mut snap = execution.current.lock().expect("snapshot lock");
            run_timer.finish(match &status {
                RunStatus::Succeeded => OperationOutcome::Succeeded,
                RunStatus::Failed(RunError::Cancelled | RunError::Deadline) => {
                    OperationOutcome::Cancelled
                }
                RunStatus::Failed(_) | RunStatus::Running => OperationOutcome::Failed,
            });
            snap.status = status.clone();
            Execution::publish(&execution.events, &mut snap, EventKind::Terminal(status));
        });
        (
            Run {
                current: current.clone(),
                stop: RunCancellation(stop),
                task,
            },
            Observer {
                events: rx,
                current,
            },
        )
    }
}

impl<V: StateValue> Execution<V> {
    fn publish(events: &broadcast::Sender<Event<V>>, snap: &mut Snapshot<V>, kind: EventKind) {
        snap.sequence += 1;
        let _ = events.send(Event {
            state: snap.state.clone(),
            identity: snap.identity.clone(),
            step: snap.step,
            sequence: snap.sequence,
            kind,
        });
    }

    fn check(&self) -> Result<(), RunError> {
        if *self.stop.borrow() {
            return Err(RunError::Cancelled);
        }
        if self.limits.deadline.is_some_and(|t| t <= Instant::now()) {
            return Err(RunError::Deadline);
        }
        Ok(())
    }

    async fn drive(&self, mut next: Vec<String>) -> Result<(), RunError> {
        while !next.is_empty() {
            self.check()?;
            let snap = self.current.lock().expect("snapshot lock").clone();
            if snap.step >= self.limits.steps {
                return Err(RunError::StepLimit);
            }
            let committed_nodes = self.commit.as_ref().map(|_| next.clone());
            let review = self.commit.as_ref().map(|_| Arc::new(Mutex::new(None)));
            let outputs = self.step(&snap, next, review.clone()).await?;
            let (state, targets) = self.plan.merge(&snap.state, outputs)?;
            self.check()?;
            let outcome = match (&self.commit, committed_nodes) {
                (Some((_, commit)), Some(nodes)) => {
                    let review =
                        review.and_then(|pending| pending.lock().expect("step review lock").take());
                    commit(StepCommit {
                        review,
                        step: snap.step,
                        previous: snap.state.clone(),
                        nodes,
                        state: state.clone(),
                        targets: targets.clone(),
                    })
                    .await?
                }
                _ => CommitOutcome::Continue,
            };
            if matches!(outcome, CommitOutcome::AlreadyParked) {
                return Ok(());
            }
            let mut current = self.current.lock().expect("snapshot lock");
            current.state = Arc::new(state);
            current.step += 1;
            Self::publish(&self.events, &mut current, EventKind::Committed);
            if matches!(outcome, CommitOutcome::Park) {
                return Ok(());
            }
            next = targets;
        }
        Ok(())
    }

    async fn step(
        &self,
        snap: &Snapshot<V>,
        next: Vec<String>,
        review: Option<graph::ReviewSlot>,
    ) -> Result<BTreeMap<usize, (String, NodeOutput<V>)>, RunError> {
        let mut work = next.into_iter().enumerate();
        let mut children = JoinSet::new();
        let mut stop = self.stop.clone();
        let deadline = async {
            match self.limits.deadline {
                Some(t) => sleep_until(t).await,
                None => pending().await,
            }
        };
        tokio::pin!(deadline);
        let mut outputs = BTreeMap::new();
        let result = async {
            loop {
                self.check()?;
                while children.len() < self.limits.concurrency.get() {
                    let Some((i, name)) = work.next() else { break };
                    self.check()?;
                    let current = self.current.clone();
                    let events = self.events.clone();
                    let node = name.clone();
                    let timer = self
                        .diagnostics
                        .start_at(snap.step + 1, || Operation::Node { name: name.clone() });
                    let diagnostics = timer.scope();
                    let progress_scope = diagnostics.clone();
                    let (scope, progress) = ProgressScope::new(Box::new(move |payload| {
                        progress_scope.progress(&payload);
                        let mut snap = current.lock().expect("snapshot lock");
                        Self::publish(
                            &events,
                            &mut snap,
                            EventKind::Custom {
                                node: node.clone(),
                                payload,
                            },
                        );
                    }));
                    let ctx = NodeContext {
                        review: review.clone(),
                        checkpoint: self.commit.as_ref().map(|(key, _)| key.clone()),
                        progress,
                        diagnostics,
                        state: snap.state.clone(),
                        identity: snap.identity.clone(),
                        step: snap.step + 1,
                        cancellation: stop.clone(),
                    };
                    let plan = self.plan.clone();
                    children.spawn(async move {
                        let _scope = scope;
                        if *ctx.cancellation.borrow() {
                            return Err(RunError::Cancelled);
                        }
                        let result = (plan.nodes[&name].call)(ctx).await;
                        timer.finish(if result.is_ok() {
                            OperationOutcome::Succeeded
                        } else {
                            OperationOutcome::Failed
                        });
                        let out = result?;
                        Ok::<_, RunError>((i, name, out))
                    });
                }
                if children.is_empty() {
                    return Ok(outputs);
                }
                let joined = tokio::select! {
                    biased;
                    _ = stop.changed()=>return Err(RunError::Cancelled),
                    _ = &mut deadline=>return Err(RunError::Deadline),
                    outcome=children.join_next()=>outcome.expect("set contains dispatched work"),
                };
                let (index, name, out) = joined.map_err(|e| RunError::Worker(e.to_string()))??;
                outputs.insert(index, (name, out));
            }
        }
        .await;
        children.shutdown().await;
        result
    }
}
