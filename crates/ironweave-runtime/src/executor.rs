use crate::{events::Current, *};
use std::{
    collections::BTreeMap,
    future::pending,
    num::NonZeroUsize,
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

/// Owning handle. Dropping it requests cancellation. Await `wait` to join all owned work.
pub struct Run<V> {
    current: Current<V>,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}
impl<V: Clone> Run<V> {
    pub fn cancel(&self) {
        self.stop.send_replace(true);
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
        self.stop.send_replace(true);
    }
}

struct Execution<V> {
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
        let (tx, rx) = broadcast::channel(limits.event_capacity.get());
        let (stop, stop_rx) = watch::channel(false);
        let current = Arc::new(Mutex::new(Snapshot {
            identity,
            graph_revision: self.plan.graph_revision.clone(),
            schema_revision: self.plan.schema_revision.clone(),
            state: Arc::new(state),
            step: 0,
            sequence: 0,
            status: RunStatus::Running,
        }));
        let execution = Execution {
            plan: self.plan.clone(),
            current: current.clone(),
            events: tx,
            limits,
            stop: stop_rx,
        };
        let entry = self.entry.clone();
        let task = tokio::spawn(async move {
            let outcome = execution.drive(entry).await;
            let status = match outcome {
                Ok(()) => RunStatus::Succeeded,
                Err(e) => RunStatus::Failed(e),
            };
            let mut snap = execution.current.lock().expect("snapshot lock");
            snap.status = status.clone();
            Execution::publish(&execution.events, &mut snap, EventKind::Terminal(status));
        });
        (
            Run {
                current: current.clone(),
                stop,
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

    async fn drive(&self, entry: String) -> Result<(), RunError> {
        let mut next = vec![entry];
        while !next.is_empty() {
            self.check()?;
            let snap = self.current.lock().expect("snapshot lock").clone();
            if snap.step >= self.limits.steps {
                return Err(RunError::StepLimit);
            }
            let outputs = self.step(&snap, next).await?;
            let (state, targets) = self.plan.merge(&snap.state, outputs)?;
            self.check()?;
            let mut current = self.current.lock().expect("snapshot lock");
            current.state = Arc::new(state);
            current.step += 1;
            Self::publish(&self.events, &mut current, EventKind::Committed);
            next = targets;
        }
        Ok(())
    }

    async fn step(
        &self,
        snap: &Snapshot<V>,
        next: Vec<String>,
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
                    let (scope, progress) = ProgressScope::new(Box::new(move |payload| {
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
                        progress,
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
                        let out = (plan.nodes[&name].call)(ctx).await?;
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
