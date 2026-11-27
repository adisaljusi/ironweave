//! Bounded, host-owned local diagnostics. Attach the sink to a graph builder or agent
//! configuration, then drain the receiver concurrently with execution. Only a host-selected
//! payload policy can publish progress content. The host installs its `tracing` subscriber.
//!
//! ```
//! use ironweave_observe::Collector;
//! use ironweave_runtime::{GraphBuilder, NodeOutput, RunIdentity, RunLimits, State};
//! use std::num::NonZeroUsize;
//!
//! # async fn example() -> Result<(), ironweave_runtime::GraphError> {
//! let capacity = NonZeroUsize::new(32).unwrap();
//! let mut collector = Collector::new("tenant", capacity, vec![]);
//! let (sink, events) = collector.channel(capacity);
//! let mut plan = GraphBuilder::<()>::new("orders", "v1");
//! plan.diagnostics(sink);
//! plan.node("lookup", [], |_| async { Ok(NodeOutput::route([])) })?;
//! let identity = RunIdentity { thread: "t".into(), run: "r".into(), parent: None };
//! let (run, _) = plan.compile("lookup")?.start(identity, State::new(), RunLimits::default());
//! tokio::join!(run.wait(), collector.collect(events));
//! assert_eq!(collector.spans().len(), 2);
//! # Ok(()) }
//! ```
mod export;
pub use export::{ExportError, ExportQueue, ExportStatus};
mod span;
use ironweave_runtime::{Diagnostic, DiagnosticReceiver, DiagnosticSink};
use serde_json::Value;
pub use span::{Cost, Kind, ModelPrice, Outcome, RunContext, Span};
use std::{collections::VecDeque, num::NonZeroUsize};

type Capture = Box<dyn Fn(Value) -> Option<Value> + Send + Sync>;

pub struct Collector {
    exporter: Option<ExportQueue>,
    tenant: String,
    parent: Option<RunContext>,
    capacity: NonZeroUsize,
    prices: Vec<ModelPrice>,
    records: VecDeque<Span>,
    capture: Option<Capture>,
    missed: u64,
    evicted: u64,
}
impl Collector {
    pub fn new(tenant: impl Into<String>, capacity: NonZeroUsize, prices: Vec<ModelPrice>) -> Self {
        Self {
            exporter: None,
            tenant: tenant.into(),
            parent: None,
            capacity,
            prices,
            records: VecDeque::new(),
            capture: None,
            missed: 0,
            evicted: 0,
        }
    }
    /// Inherit the matching parent run's trace context, including across threads.
    pub fn with_parent(mut self, parent: RunContext) -> Self {
        self.parent = Some(parent);
        self
    }
    /// Select the progress fields the host permits both local storage and export to retain.
    pub fn with_payload_policy(
        mut self,
        policy: impl Fn(Value) -> Option<Value> + Send + Sync + 'static,
    ) -> Self {
        self.capture = Some(Box::new(policy));
        self
    }
    pub fn with_exporter(mut self, exporter: ExportQueue) -> Self {
        self.exporter = Some(exporter);
        self
    }
    pub fn export_status(&self) -> Option<ExportStatus> {
        self.exporter.as_ref().map(ExportQueue::status)
    }
    /// Close the export queue and join its worker, applying its configured deadline per span.
    pub async fn finish_export(&mut self) -> Option<ExportStatus> {
        Some(self.exporter.take()?.finish().await)
    }
    pub fn channel(&self, capacity: NonZeroUsize) -> (DiagnosticSink, DiagnosticReceiver) {
        DiagnosticSink::channel(capacity, self.capture.is_some())
    }
    /// Drain until all graph/configuration handles holding the sending endpoint are dropped.
    pub async fn collect(&mut self, mut source: DiagnosticReceiver) {
        while let Some(event) = source.recv().await {
            self.record(event);
        }
        self.missed += source.lag().0;
    }
    /// Accept one event when the host already drives the receive loop.
    pub fn record(&mut self, event: Diagnostic) {
        let record = span::convert(self, event);
        tracing::debug!(target: "ironweave::observe",
                tenant=record.tenant, thread=record.thread,run=record.run,trace_id=record.trace_id,
                span_id=record.span_id,parent_span_id=record.parent_span_id.as_deref(),
                step=record.step,operation=?record.kind,outcome=?record.outcome,duration_nanos=record.duration_nanos,
                input_tokens=record.input_tokens,output_tokens=record.output_tokens,
                "operation finished");
        if let Some(queue) = &self.exporter {
            queue.submit(&record);
        }
        if self.records.len() == self.capacity.get() {
            self.records.pop_front();
            self.evicted += 1;
        }
        self.records.push_back(record);
    }
    pub fn spans(&self) -> &VecDeque<Span> {
        &self.records
    }
    pub fn missed_events(&self) -> u64 {
        self.missed
    }
    pub fn evicted_spans(&self) -> u64 {
        self.evicted
    }
}
#[cfg(feature = "otlp")]
mod otlp;
#[cfg(feature = "otlp")]
pub use otlp::OtlpHttp;
