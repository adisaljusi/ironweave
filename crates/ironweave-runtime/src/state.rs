use crate::graph::{GraphBuilder, NodeOutput};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use thiserror::Error;

pub type State<V> = BTreeMap<String, V>;
pub(crate) type Reducer<V> = Box<dyn Fn(&V, &V) -> Result<V, RunError> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RunError {
    #[error("node failed: {0}")]
    Node(String),
    #[error("node {node} selected undeclared edge {target}")]
    InvalidRoute { node: String, target: String },
    #[error("concurrent writes to {0} require a reducer")]
    Conflict(String),
    #[error("run cancelled")]
    Cancelled,
    #[error("deadline exceeded")]
    Deadline,
    #[error("step budget exhausted")]
    StepLimit,
    #[error("host reducer panicked for field {0}")]
    ReducerPanicked(String),
    #[error("worker task failed: {0}")]
    Worker(String),
}

impl<V: Clone> GraphBuilder<V> {
    pub(crate) fn merge(
        &self,
        state: &State<V>,
        outputs: BTreeMap<usize, (String, NodeOutput<V>)>,
    ) -> Result<(State<V>, Vec<String>), RunError> {
        let mut state = state.clone();
        let mut next = Vec::new();
        let mut queued = BTreeSet::new();
        let mut written = BTreeSet::new();
        for (_, (name, out)) in outputs {
            for target in out.next {
                if !self.nodes[&name].successors.contains(&target) {
                    return Err(RunError::InvalidRoute { node: name, target });
                }
                if queued.insert(target.clone()) {
                    next.push(target)
                }
            }
            for (key, write) in out.writes {
                if !self.reducers.contains_key(&key) && !written.insert(key.clone()) {
                    return Err(RunError::Conflict(key));
                }
                let value = match (self.reducers.get(&key), state.get(&key)) {
                    (Some(reduce), Some(prior)) => {
                        catch_unwind(AssertUnwindSafe(|| reduce(prior, &write)))
                            .map_err(|_| RunError::ReducerPanicked(key.clone()))??
                    }
                    _ => write,
                };
                state.insert(key, value);
            }
        }
        Ok((state, next))
    }
}
