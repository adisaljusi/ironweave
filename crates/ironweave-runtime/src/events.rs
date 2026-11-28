use crate::{RunError, State};
use std::sync::{Arc, Mutex};
use thiserror::Error;
use tokio::sync::broadcast;

/// Run and parent IDs are supplied by the embedding host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunIdentity {
    pub thread: String,
    pub run: String,
    pub parent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunStatus {
    Running,
    Succeeded,
    Failed(RunError),
}

#[derive(Clone, Debug)]
pub struct Snapshot<V> {
    pub identity: RunIdentity,
    pub graph_revision: String,
    pub schema_revision: String,
    pub state: Arc<State<V>>,
    pub step: u64,
    pub sequence: u64,
    pub status: RunStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    Custom {
        node: String,
        payload: serde_json::Value,
    },
    Committed,
    Terminal(RunStatus),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event<V> {
    /// State at this event sequence.
    pub state: Arc<State<V>>,
    pub identity: RunIdentity,
    pub step: u64,
    pub sequence: u64,
    pub kind: EventKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("observer missed {0} events")]
pub struct Lagged(pub u64);

pub(crate) type Current<V> = Arc<Mutex<Snapshot<V>>>;

pub struct Observer<V> {
    pub(crate) events: broadcast::Receiver<Event<V>>,
    pub(crate) current: Current<V>,
}
impl<V: Clone> Observer<V> {
    pub async fn recv(&mut self) -> Result<Option<Event<V>>, Lagged> {
        match self.events.recv().await {
            Ok(event) => Ok(Some(event)),
            Err(broadcast::error::RecvError::Closed) => Ok(None),
            Err(broadcast::error::RecvError::Lagged(n)) => Err(Lagged(n)),
        }
    }
    /// Consume an already buffered event when batching a best-effort observer.
    pub fn try_recv(&mut self) -> Result<Option<Event<V>>, Lagged> {
        match self.events.try_recv() {
            Ok(e) => Ok(Some(e)),
            Err(broadcast::error::TryRecvError::Lagged(n)) => Err(Lagged(n)),
            Err(broadcast::error::TryRecvError::Empty | broadcast::error::TryRecvError::Closed) => {
                Ok(None)
            }
        }
    }
    /// Read the latest committed state and restart observation after its sequence.
    pub fn resync(&mut self) -> Snapshot<V> {
        let guard = self.current.lock().expect("snapshot lock");
        let snap = guard.clone();
        self.events = self.events.resubscribe();
        snap
    }
}

/// Emits live node progress while its operation is active. Retained handles become inert
/// when the node completes or is cancelled. Progress never commits state.
#[derive(Clone)]
pub struct Progress(std::sync::Weak<Mutex<Option<ProgressSink>>>);
type ProgressSink = Box<dyn Fn(serde_json::Value) + Send + Sync>;
pub(crate) struct ProgressScope(Arc<Mutex<Option<ProgressSink>>>);
impl ProgressScope {
    pub(crate) fn new(sink: ProgressSink) -> (Self, Progress) {
        let active = Arc::new(Mutex::new(Some(sink)));
        let progress = Progress(Arc::downgrade(&active));
        (Self(active), progress)
    }
}
impl Drop for ProgressScope {
    fn drop(&mut self) {
        self.0.lock().expect("progress lock").take();
    }
}
impl Progress {
    pub fn emit(&self, payload: serde_json::Value) {
        if let Some(active) = self.0.upgrade() {
            if let Some(sink) = active.lock().expect("progress lock").as_ref() {
                sink(payload);
            }
        }
    }
}
