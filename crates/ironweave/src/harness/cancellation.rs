use crate::agent::RunCancellation;
use std::sync::{Arc, Mutex, MutexGuard};

/// Host-owned signal shared with a parent invocation. Cancellation stops active
/// children and prevents new child runs. Await the delegation to join its tasks.
#[derive(Clone)]
pub struct HarnessCancellation(Arc<Mutex<Option<Vec<RunCancellation>>>>);
impl HarnessCancellation {
    pub(super) fn new() -> Self {
        Self(Arc::new(Mutex::new(Some(Vec::new()))))
    }
    pub(super) fn active(&self) -> MutexGuard<'_, Option<Vec<RunCancellation>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn cancel(&self) {
        let children = self.active().take();
        if let Some(children) = children {
            for child in children {
                child.cancel();
            }
        }
    }
}
