use crate::{RunError, RunIdentity, State, state::Reducer};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
    sync::Arc,
};
use thiserror::Error;
use tokio::sync::watch;

pub(crate) enum StepReview {
    Propose(crate::ProposedCall),
    Published(crate::Review),
}
pub(crate) type ReviewSlot = Arc<std::sync::Mutex<Option<StepReview>>>;

/// All siblings receive the same immutable state and one-based step number.
pub struct NodeContext<V> {
    pub(crate) review: Option<ReviewSlot>,
    /// Tenant and thread selected by the host for durable execution.
    pub checkpoint: Option<crate::ThreadKey>,
    pub state: Arc<State<V>>,
    pub identity: RunIdentity,
    pub step: u64,
    pub progress: crate::Progress,
    pub diagnostics: crate::DiagnosticScope,
    pub cancellation: watch::Receiver<bool>,
}

impl<V> NodeContext<V> {
    /// Publish a single review with this step's state and continuation at the commit barrier.
    pub fn request_review(&self, proposal: crate::ProposedCall) -> Result<(), RunError> {
        self.set_review(StepReview::Propose(proposal))
    }

    /// Stop at a review already published by the receiver's version check. The supervisor
    /// verifies that exact revision before stopping without committing another step.
    pub fn park_at_review(&self, review: crate::Review) -> Result<(), RunError> {
        self.set_review(StepReview::Published(review))
    }

    fn set_review(&self, review: StepReview) -> Result<(), RunError> {
        let slot = self
            .review
            .as_ref()
            .ok_or_else(|| RunError::Node("review requires a durable run".into()))?;
        let mut pending = slot.lock().expect("step review lock");
        if pending.is_some() {
            return Err(RunError::Conflict("pending review".into()));
        }
        *pending = Some(review);
        Ok(())
    }
}

pub struct NodeOutput<V> {
    pub writes: State<V>,
    /// Selected outgoing edges, in dispatch order. Duplicate destinations coalesce at the barrier.
    pub next: Vec<String>,
}
impl<V> NodeOutput<V> {
    pub fn route<'a>(next: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            writes: BTreeMap::new(),
            next: next.into_iter().map(str::to_owned).collect(),
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GraphError {
    #[error("duplicate node {0}")]
    DuplicateNode(String),
    #[error("duplicate reducer for {0}")]
    DuplicateReducer(String),
    #[error("unknown node {0}")]
    UnknownNode(String),
}

type NodeFuture<V> = Pin<Box<dyn Future<Output = Result<NodeOutput<V>, RunError>> + Send>>;
pub(crate) struct Node<V> {
    pub successors: BTreeSet<String>,
    pub call: Box<dyn Fn(NodeContext<V>) -> NodeFuture<V> + Send + Sync>,
}

type FinishHook = Box<dyn Fn(&crate::RunStatus) + Send + Sync>;

/// Registers the nodes, allowed edges, and field reducers of one graph revision.
pub struct GraphBuilder<V> {
    pub(crate) diagnostics: Option<crate::DiagnosticSink>,
    pub(crate) finish: Option<FinishHook>,
    pub(crate) graph_revision: String,
    pub(crate) schema_revision: String,
    pub(crate) nodes: BTreeMap<String, Node<V>>,
    pub(crate) reducers: BTreeMap<String, Reducer<V>>,
}
impl<V: crate::StateValue> GraphBuilder<V> {
    pub fn new(graph_revision: impl Into<String>, schema_revision: impl Into<String>) -> Self {
        Self {
            graph_revision: graph_revision.into(),
            schema_revision: schema_revision.into(),
            finish: None,
            nodes: BTreeMap::new(),
            diagnostics: None,
            reducers: BTreeMap::new(),
        }
    }

    /// Observe terminal status after all node work has finished, including cancellation.
    pub fn on_finish(&mut self, hook: impl Fn(&crate::RunStatus) + Send + Sync + 'static) {
        self.finish = Some(Box::new(hook));
    }

    /// Publish completed operations without blocking graph execution on the consumer.
    pub fn diagnostics(&mut self, sink: crate::DiagnosticSink) {
        self.diagnostics = Some(sink);
    }

    /// Register a host operation and the set of nodes it may schedule for the next step.
    pub fn node<'a, F, Fut>(
        &mut self,
        name: &str,
        successors: impl IntoIterator<Item = &'a str>,
        call: F,
    ) -> Result<(), GraphError>
    where
        F: Fn(NodeContext<V>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<NodeOutput<V>, RunError>> + Send + 'static,
    {
        if self.nodes.contains_key(name) {
            return Err(GraphError::DuplicateNode(name.into()));
        }
        self.nodes.insert(
            name.into(),
            Node {
                successors: successors.into_iter().map(str::to_owned).collect(),
                call: Box::new(move |ctx| Box::pin(call(ctx))),
            },
        );
        Ok(())
    }

    /// Fold writes, in dispatch order, starting with the previously committed value if present.
    pub fn reducer(
        &mut self,
        field: &str,
        reduce: impl Fn(&V, &V) -> Result<V, RunError> + Send + Sync + 'static,
    ) -> Result<(), GraphError> {
        if self.reducers.contains_key(field) {
            return Err(GraphError::DuplicateReducer(field.into()));
        }
        self.reducers.insert(field.into(), Box::new(reduce));
        Ok(())
    }

    /// Validate every edge and select the first node. Cycles are allowed.
    pub fn compile(self, entry: &str) -> Result<Graph<V>, GraphError> {
        for target in std::iter::once(entry).chain(
            self.nodes
                .values()
                .flat_map(|n| n.successors.iter().map(String::as_str)),
        ) {
            if !self.nodes.contains_key(target) {
                return Err(GraphError::UnknownNode(target.into()));
            }
        }
        Ok(Graph {
            plan: Arc::new(self),
            entry: entry.into(),
        })
    }
}

/// A validated graph that can run repeatedly or concurrently with independent state.
pub struct Graph<V> {
    pub(crate) plan: Arc<GraphBuilder<V>>,
    pub(crate) entry: String,
}

impl<V> Graph<V> {
    /// Return the compiled topology in deterministic node and edge order.
    pub fn topology(&self) -> impl Iterator<Item = (&str, &BTreeSet<String>)> {
        self.plan
            .nodes
            .iter()
            .map(|(id, node)| (id.as_str(), &node.successors))
    }
}
