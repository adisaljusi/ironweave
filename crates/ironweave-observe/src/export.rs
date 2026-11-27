use crate::Span;
use std::{
    future::Future,
    num::NonZeroUsize,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::mpsc, task::JoinHandle, time::timeout};

/// Bounded categories deliberately exclude endpoint URLs, credentials and remote error text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    #[error("invalid exporter configuration")]
    Configuration,
    #[error("export endpoint unavailable")]
    Unavailable,
    #[error("receiver rejected spans")]
    Rejected,
    #[error("invalid collector response")]
    Protocol,
    #[error("export deadline exceeded")]
    TimedOut,
    #[error("export worker stopped")]
    WorkerStopped,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExportStatus {
    pub delivered: u64,
    pub failed: u64,
    pub dropped: u64,
    pub last_error: Option<ExportError>,
}

/// Runs a host-provided exporter on a separate task. The queue drops new spans when full.
pub struct ExportQueue {
    sender: Option<mpsc::Sender<Span>>,
    worker: JoinHandle<()>,
    status: Arc<Mutex<ExportStatus>>,
}
impl ExportQueue {
    pub fn spawn<F, Fut>(capacity: NonZeroUsize, deadline: Duration, mut export: F) -> Self
    where
        F: FnMut(Span) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), ExportError>> + Send + 'static,
    {
        let (sender, mut receiver) = mpsc::channel(capacity.get());
        let status = Arc::new(Mutex::new(ExportStatus::default()));
        let updates = status.clone();
        let worker = tokio::spawn(async move {
            while let Some(span) = receiver.recv().await {
                let result = timeout(deadline, export(span))
                    .await
                    .unwrap_or(Err(ExportError::TimedOut));
                let mut stats = updates.lock().expect("export status");
                match result {
                    Ok(()) => stats.delivered += 1,
                    Err(error) => {
                        stats.failed += 1;
                        stats.last_error = Some(error);
                    }
                }
            }
        });
        Self {
            sender: Some(sender),
            worker,
            status,
        }
    }
    pub(crate) fn submit(&self, span: &Span) {
        if let Some(sender) = &self.sender {
            if let Err(error) = sender.try_send(span.clone()) {
                let mut stats = self.status.lock().expect("export status");
                stats.dropped += 1;
                if matches!(error, mpsc::error::TrySendError::Closed(_)) {
                    stats.last_error = Some(ExportError::WorkerStopped);
                }
            }
        }
    }
    pub fn status(&self) -> ExportStatus {
        *self.status.lock().expect("export status")
    }
    pub async fn finish(mut self) -> ExportStatus {
        self.sender.take();
        if (&mut self.worker).await.is_err() {
            self.status.lock().expect("export status").last_error =
                Some(ExportError::WorkerStopped);
        }
        self.status()
    }
}
impl Drop for ExportQueue {
    fn drop(&mut self) {
        self.worker.abort();
    }
}
