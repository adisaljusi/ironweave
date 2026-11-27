use ironweave_runtime::{Diagnostic, Operation, OperationOutcome};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::UNIX_EPOCH;

/// Rates are nano-units of the named currency per reported token.
#[derive(Clone, Deserialize, Debug)]
pub struct ModelPrice {
    pub model: String,
    pub version: String,
    pub source: String,
    pub currency: String,
    pub input_nanos_per_token: u64,
    pub output_nanos_per_token: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Cost {
    pub nanos: u64,
    pub currency: String,
    pub price_version: String,
    pub source: String,
}
impl ModelPrice {
    fn cost(&self, input: u64, output: u64) -> Option<Cost> {
        let nanos = self
            .input_nanos_per_token
            .checked_mul(input)?
            .checked_add(self.output_nanos_per_token.checked_mul(output)?)?;
        Some(Cost {
            nanos,
            currency: self.currency.clone(),
            price_version: self.version.clone(),
            source: self.source.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Run,
    Node,
    Model,
    Tool,
    Progress,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    Failed,
    Cancelled,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Span {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub tenant: String,
    pub thread: String,
    pub run: String,
    pub parent_run: Option<String>,
    pub step: u64,
    pub kind: Kind,
    pub name: String,
    pub outcome: Outcome,
    pub start_unix_nanos: u64,
    pub duration_nanos: u64,
    pub call_id: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost: Option<Cost>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
}

// Prefix every variable-width component with its length to keep ID namespaces distinct.
fn id(parts: &[&[u8]], bytes: usize) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update(u64::try_from(part.len()).unwrap_or(u64::MAX).to_be_bytes());
        digest.update(part);
    }
    let hex = format!("{:x}", digest.finalize());
    hex[..bytes * 2].to_owned()
}
/// Propagate the root run span into a delegated run, including across threads.
#[derive(Clone, Debug)]
pub struct RunContext {
    tenant: String,
    run: String,
    trace_id: String,
    span_id: String,
}
fn operation_id(tenant: &str, thread: &str, run: &str, index: u64) -> String {
    id(
        &[
            b"span",
            tenant.as_bytes(),
            thread.as_bytes(),
            run.as_bytes(),
            &index.to_be_bytes(),
        ],
        8,
    )
}
impl super::Collector {
    /// Can be called before starting the parent so a running child can inherit its context.
    pub fn run_context(&self, identity: &ironweave_runtime::RunIdentity) -> RunContext {
        let root = identity.parent.as_deref().unwrap_or(&identity.run);
        let trace_id = self
            .parent_context(identity)
            .map(|parent| parent.trace_id.clone())
            .unwrap_or_else(|| {
                id(
                    &[
                        b"trace",
                        self.tenant.as_bytes(),
                        identity.thread.as_bytes(),
                        root.as_bytes(),
                    ],
                    16,
                )
            });
        RunContext {
            tenant: self.tenant.clone(),
            run: identity.run.clone(),
            trace_id,
            span_id: operation_id(&self.tenant, &identity.thread, &identity.run, 0),
        }
    }
    fn parent_context(&self, id: &ironweave_runtime::RunIdentity) -> Option<&RunContext> {
        self.parent.as_ref().filter(|parent| {
            parent.tenant == self.tenant && Some(&parent.run) == id.parent.as_ref()
        })
    }
}
pub(crate) fn convert(collector: &super::Collector, event: Diagnostic) -> Span {
    let identity = event.identity;
    let context = collector.run_context(&identity);
    let span_id =
        |run: &str, index: u64| operation_id(&collector.tenant, &identity.thread, run, index);
    let trace_id = context.trace_id;
    let parent_span_id = event
        .parent_id
        .map(|index| span_id(&identity.run, index))
        .or_else(|| {
            collector
                .parent_context(&identity)
                .map(|parent| parent.span_id.clone())
        })
        .or_else(|| identity.parent.as_deref().map(|run| span_id(run, 0)));
    let mut span = Span {
        trace_id,
        span_id: span_id(&identity.run, event.id),
        parent_span_id,
        tenant: collector.tenant.clone(),
        thread: identity.thread,
        run: identity.run,
        parent_run: identity.parent,
        step: event.step,
        kind: Kind::Run,
        name: "run".into(),
        outcome: match event.outcome {
            OperationOutcome::Succeeded => Outcome::Succeeded,
            OperationOutcome::Failed => Outcome::Failed,
            OperationOutcome::Cancelled => Outcome::Cancelled,
        },
        start_unix_nanos: u64::try_from(
            event
                .started_at
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        )
        .unwrap_or(u64::MAX),
        duration_nanos: u64::try_from(event.duration.as_nanos()).unwrap_or(u64::MAX),
        call_id: None,
        input_tokens: None,
        output_tokens: None,
        cost: None,
        payload: None,
    };
    match event.operation {
        Operation::Run => {}
        Operation::Node { name } => {
            span.kind = Kind::Node;
            span.name = name;
        }
        Operation::Model { model, usage } => {
            span.kind = Kind::Model;
            if let Some((input, output)) = usage {
                span.input_tokens = Some(input);
                span.output_tokens = Some(output);
                let mut matches = collector.prices.iter().filter(|p| p.model == model);
                if let Some(price) = matches.next() {
                    if matches.next().is_none()
                        && !price.version.trim().is_empty()
                        && !price.source.trim().is_empty()
                        && !price.currency.trim().is_empty()
                    {
                        span.cost = price.cost(input, output);
                    }
                }
            }
            span.name = model;
        }
        Operation::Tool { name, call_id } => {
            span.kind = Kind::Tool;
            span.name = name;
            span.call_id = Some(call_id);
        }
        Operation::Progress { payload } => {
            span.kind = Kind::Progress;
            span.name = "progress".into();
            span.payload = payload
                .and_then(|value| collector.capture.as_ref().and_then(|policy| policy(value)));
        }
    };
    span
}
