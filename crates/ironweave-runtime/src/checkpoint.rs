//! Versioned, append-only thread snapshots. Revision zero means the thread is absent.
use crate::{Effect, Review};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, future::Future, sync::Mutex};
use thiserror::Error;

mod allowance;
pub use allowance::*;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ThreadKey {
    pub tenant: String,
    pub thread: String,
}
impl ThreadKey {
    pub fn new(tenant: impl Into<String>, thread: impl Into<String>) -> Self {
        Self {
            tenant: tenant.into(),
            thread: thread.into(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphVersion {
    pub graph: String,
    pub schema: String,
}
impl GraphVersion {
    pub fn new(graph: impl Into<String>, schema: impl Into<String>) -> Self {
        Self {
            graph: graph.into(),
            schema: schema.into(),
        }
    }
}

#[derive(Debug, Error)]
pub enum RecoveryError {
    #[error("thread or revision not found")]
    Missing,
    #[error("checkpoint revision conflict or decision already consumed")]
    Conflict,
    #[error("incompatible graph or state schema")]
    Incompatible,
    #[error("unsupported checkpoint format {0}")]
    Format(i64),
    #[error("invalid tool arguments: {0}")]
    Invalid(String),
    #[error("storage failure: {0}")]
    Storage(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("receiver failure: {0}")]
    Receiver(String),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub owner: ThreadKey,
    pub revision: u64,
    pub run: String,
    pub graph: GraphVersion,
    pub step: u64,
    pub state: BTreeMap<String, Value>,
    /// Run-local reservations made before external I/O, separate from committed node input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bookkeeping: Option<AgentBookkeeping>,
    /// Durable call identities that have consumed a logical tool allowance.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub charged_tools: std::collections::BTreeSet<String>,
    pub next: Vec<String>,
    pub completed: BTreeMap<String, Value>,
    pub interrupt: Option<Review>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub decisions: BTreeMap<String, crate::RecordedDecision>,
    pub effects: BTreeMap<String, Effect>,
    pub cancelled: bool,
    pub parent: Option<String>,
}
impl Checkpoint {
    pub fn new_input(
        owner: ThreadKey,
        run: impl Into<String>,
        graph: GraphVersion,
        next: Vec<String>,
    ) -> Self {
        Self {
            owner,
            revision: 1,
            run: run.into(),
            graph,
            next,
            step: 0,
            state: BTreeMap::new(),
            bookkeeping: None,
            charged_tools: Default::default(),
            completed: BTreeMap::new(),
            interrupt: None,
            decisions: BTreeMap::new(),
            effects: BTreeMap::new(),
            cancelled: false,
            parent: None,
        }
    }
    /// Start another invocation on a completed thread. Keep its committed graph state;
    /// the previous run's call IDs and effects remain available in historical revisions.
    pub fn new_turn(&self, run: impl Into<String>, next: Vec<String>) -> StoreResult<Self> {
        if !self.next.is_empty()
            || self.interrupt.is_some()
            || self
                .effects
                .values()
                .any(|effect| !matches!(effect, Effect::Receipt { .. }))
        {
            return Err(RecoveryError::Conflict);
        }
        let mut turn = Self::new_input(self.owner.clone(), run, self.graph.clone(), next);
        if turn.run == self.run {
            return Err(RecoveryError::Conflict);
        }
        turn.state = self.state.clone();
        turn.revision = self
            .revision
            .checked_add(1)
            .ok_or(RecoveryError::Conflict)?;
        Ok(turn)
    }
    /// Fork at a chosen revision. A new branch cannot inherit permission to dispatch a write.
    pub fn fork(
        &self,
        destination: ThreadKey,
        run: impl Into<String>,
        next: Vec<String>,
    ) -> Result<Self, RecoveryError> {
        let mut branch = Self::new_input(destination, run, self.graph.clone(), next);
        if branch.run == self.run {
            return Err(RecoveryError::Conflict);
        }
        branch.state = self.state.clone();
        branch.parent = Some(self.run.clone());
        branch.completed = self.completed.clone();
        for call in self.effects.keys() {
            branch.completed.remove(call);
        }
        Ok(branch)
    }
    /// Verify the row and its pending authorization belong to the requested thread.
    pub fn verify_owner(&self, key: &ThreadKey) -> StoreResult<()> {
        if &self.owner != key
            || self
                .interrupt
                .as_ref()
                .is_some_and(|review| &review.owner != key || review.run != self.run)
        {
            return Err(RecoveryError::Conflict);
        }
        Ok(())
    }
    pub fn advance(&self) -> Result<Self, RecoveryError> {
        let mut next = self.clone();
        next.revision = self
            .revision
            .checked_add(1)
            .ok_or(RecoveryError::Conflict)?;
        Ok(next)
    }
}

pub type StoreResult<T> = Result<T, RecoveryError>;
/// A successful compare-and-swap makes the entire next revision visible atomically.
pub trait CheckpointStore: Send + Sync {
    fn load(&self, key: &ThreadKey) -> impl Future<Output = StoreResult<Checkpoint>> + Send;
    fn load_revision(
        &self,
        key: &ThreadKey,
        revision: u64,
    ) -> impl Future<Output = StoreResult<Checkpoint>> + Send;
    fn compare_and_swap(
        &self,
        key: &ThreadKey,
        expected: u64,
        next: &Checkpoint,
    ) -> impl Future<Output = StoreResult<()>> + Send;
    fn resume(
        &self,
        key: &ThreadKey,
        graph: &GraphVersion,
    ) -> impl Future<Output = StoreResult<Checkpoint>> + Send {
        async move {
            let row = self.load(key).await?;
            row.verify_owner(key)?;
            if &row.graph != graph {
                return Err(RecoveryError::Incompatible);
            }
            Ok(row)
        }
    }
}
#[derive(Default)]
pub struct MemoryCheckpoints(Mutex<BTreeMap<ThreadKey, BTreeMap<u64, Checkpoint>>>);
impl CheckpointStore for MemoryCheckpoints {
    async fn load(&self, key: &ThreadKey) -> StoreResult<Checkpoint> {
        self.0
            .lock()
            .expect("checkpoint lock")
            .get(key)
            .and_then(|rows| rows.last_key_value())
            .map(|(_, cp)| cp.clone())
            .ok_or(RecoveryError::Missing)
    }
    async fn load_revision(&self, key: &ThreadKey, revision: u64) -> StoreResult<Checkpoint> {
        self.0
            .lock()
            .expect("checkpoint lock")
            .get(key)
            .and_then(|rows| rows.get(&revision))
            .cloned()
            .ok_or(RecoveryError::Missing)
    }
    async fn compare_and_swap(
        &self,
        key: &ThreadKey,
        expected: u64,
        next: &Checkpoint,
    ) -> StoreResult<()> {
        next.verify_owner(key)?;
        let mut rows = self.0.lock().expect("checkpoint lock");
        let history = rows.entry(key.clone()).or_default();
        if history.last_key_value().map_or(0, |(r, _)| *r) != expected
            || expected.checked_add(1) != Some(next.revision)
        {
            return Err(RecoveryError::Conflict);
        }
        history.insert(next.revision, next.clone());
        Ok(())
    }
}

mod run;
pub use run::DurableRun;
