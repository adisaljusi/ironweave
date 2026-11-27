//! Optional bounded observation of completed operations. The host owns the receiver.
use crate::{Lagged, RunIdentity};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{sync::mpsc, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationOutcome {
    Succeeded,
    Failed,
    Cancelled,
}
#[derive(Clone, Debug)]
pub enum Operation {
    Run,
    Node {
        name: String,
    },
    Model {
        model: String,
        usage: Option<(u64, u64)>,
    },
    Tool {
        name: String,
        call_id: String,
    },
    Progress {
        payload: Option<serde_json::Value>,
    },
}
#[derive(Debug)]
pub struct Diagnostic {
    pub identity: RunIdentity,
    pub id: u64,
    pub parent_id: Option<u64>,
    pub step: u64,
    pub started_at: SystemTime,
    pub duration: Duration,
    pub operation: Operation,
    pub outcome: OperationOutcome,
}
#[derive(Clone)]
pub struct DiagnosticSink {
    tx: mpsc::Sender<Diagnostic>,
    capture_payload: bool,
    lag: Arc<AtomicU64>,
}
pub struct DiagnosticReceiver {
    rx: mpsc::Receiver<Diagnostic>,
    lag: Arc<AtomicU64>,
}
impl DiagnosticSink {
    pub fn channel(capacity: NonZeroUsize, capture_payload: bool) -> (Self, DiagnosticReceiver) {
        let (tx, rx) = mpsc::channel(capacity.get());
        let lag = Arc::new(AtomicU64::new(0));
        (
            Self {
                tx,
                capture_payload,
                lag: lag.clone(),
            },
            DiagnosticReceiver { rx, lag },
        )
    }
}
impl DiagnosticReceiver {
    /// Completes after every sender is dropped and all queued records are read.
    pub async fn recv(&mut self) -> Option<Diagnostic> {
        self.rx.recv().await
    }
    pub fn lag(&self) -> Lagged {
        Lagged(self.lag.load(Ordering::Relaxed))
    }
}

struct RunDiagnostics {
    identity: RunIdentity,
    sink: DiagnosticSink,
    next: AtomicU64,
    start: Instant,
    wall: SystemTime,
}

/// Parent context inherited by child operations. The default scope is inert.
#[derive(Clone, Default)]
pub struct DiagnosticScope {
    run: Option<Arc<RunDiagnostics>>,
    id: u64,
    step: u64,
}

/// Completes a timed operation. Dropping an unfinished operation records cancellation.
pub struct OperationTimer(Option<TimedOperation>);
struct TimedOperation {
    scope: DiagnosticScope,
    parent: Option<u64>,
    start: Duration,
    kind: Operation,
}
impl OperationTimer {
    pub(crate) fn run(sink: Option<&DiagnosticSink>, identity: &RunIdentity) -> Self {
        Self(sink.map(|sink| TimedOperation {
            scope: DiagnosticScope {
                run: Some(Arc::new(RunDiagnostics {
                    identity: identity.clone(),
                    sink: sink.clone(),
                    next: AtomicU64::new(1),
                    start: Instant::now(),
                    wall: SystemTime::now(),
                })),
                ..Default::default()
            },
            parent: None,
            start: Duration::ZERO,
            kind: Operation::Run,
        }))
    }
    pub fn scope(&self) -> DiagnosticScope {
        self.0
            .as_ref()
            .map(|op| op.scope.clone())
            .unwrap_or_default()
    }
    /// Retains the provider's response model and optional input/output token counts.
    pub fn model_response(&mut self, model: &str, usage: Option<(u64, u64)>) {
        if let Some(TimedOperation {
            kind:
                Operation::Model {
                    model: id,
                    usage: tokens,
                },
            ..
        }) = &mut self.0
        {
            model.clone_into(id);
            *tokens = usage;
        }
    }
    pub fn finish(mut self, outcome: OperationOutcome) {
        self.publish(outcome);
    }
    fn publish(&mut self, outcome: OperationOutcome) {
        let Some(op) = self.0.take() else { return };
        let Some(run) = op.scope.run else { return };
        let record = Diagnostic {
            identity: run.identity.clone(),
            id: op.scope.id,
            parent_id: op.parent,
            step: op.scope.step,
            started_at: run.wall + op.start,
            duration: run.start.elapsed().saturating_sub(op.start),
            operation: op.kind,
            outcome,
        };
        if let Err(mpsc::error::TrySendError::Full(_)) = run.sink.tx.try_send(record) {
            run.sink.lag.fetch_add(1, Ordering::Relaxed);
        }
    }
}
impl Drop for OperationTimer {
    fn drop(&mut self) {
        self.publish(OperationOutcome::Cancelled);
    }
}
impl DiagnosticScope {
    pub fn start(&self, operation: impl FnOnce() -> Operation) -> OperationTimer {
        self.start_at(self.step, operation)
    }
    pub(crate) fn start_at(
        &self,
        step: u64,
        operation: impl FnOnce() -> Operation,
    ) -> OperationTimer {
        OperationTimer(self.run.as_ref().map(|run| TimedOperation {
            scope: Self {
                run: self.run.clone(),
                id: run.next.fetch_add(1, Ordering::Relaxed),
                step,
            },
            parent: Some(self.id),
            start: run.start.elapsed(),
            kind: operation(),
        }))
    }
    pub(crate) fn progress(&self, payload: &serde_json::Value) {
        self.start(|| Operation::Progress {
            payload: self
                .run
                .as_ref()
                .filter(|r| r.sink.capture_payload)
                .map(|_| payload.clone()),
        })
        .finish(OperationOutcome::Succeeded);
    }
}
