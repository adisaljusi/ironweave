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
    /// Read the latest committed state and restart observation after its sequence.
    pub fn resync(&mut self) -> Snapshot<V> {
        let guard = self.current.lock().expect("snapshot lock");
        let snap = guard.clone();
        self.events = self.events.resubscribe();
        snap
    }
}
