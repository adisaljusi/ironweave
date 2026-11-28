//! Checkpoint decorator for process-crash qualification in either host.
use ironweave_runtime::{
    Checkpoint, CheckpointStore, Effect, RecoveryError, StoreResult, ThreadKey,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct ReceiptGate<S> {
    inner: Arc<S>,
    dir: PathBuf,
}
impl<S> ReceiptGate<S> {
    pub fn new(inner: Arc<S>, dir: &Path) -> Self {
        Self {
            inner,
            dir: dir.to_owned(),
        }
    }
}
impl<S: CheckpointStore> CheckpointStore for ReceiptGate<S> {
    async fn load(&self, key: &ThreadKey) -> StoreResult<Checkpoint> {
        self.inner.load(key).await
    }
    async fn load_revision(&self, key: &ThreadKey, rev: u64) -> StoreResult<Checkpoint> {
        self.inner.load_revision(key, rev).await
    }
    async fn compare_and_swap(
        &self,
        key: &ThreadKey,
        expected: u64,
        next: &Checkpoint,
    ) -> StoreResult<()> {
        self.inner.compare_and_swap(key, expected, next).await?;
        if self.dir.join("hold-receipt").exists()
            && next
                .effects
                .values()
                .any(|e| matches!(e, Effect::Receipt { .. }))
        {
            fs::write(self.dir.join("receipt-committed"), [])
                .map_err(|e| RecoveryError::Storage(Box::new(e)))?;
            std::future::pending::<()>().await;
        }
        Ok(())
    }
}
