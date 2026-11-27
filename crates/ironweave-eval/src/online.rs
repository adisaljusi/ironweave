use crate::{Assessment, Dataset, EvalError, Evaluator, Example, Score, TraceSource, Version};
use ironweave_observe::{Kind, Outcome, Span};
use serde_json::Value;
use std::num::NonZeroUsize;
use tokio::sync::mpsc::{self, Receiver, Sender, error::TrySendError};

/// Samples the first eligible completed run and then every Nth run for this tenant.
/// Host code drains the bounded receiver independently. Dropping the receiver
/// stops evaluation without affecting a producer or the completed run.
pub fn sample_channel(
    tenant: &str,
    every: NonZeroUsize,
    capacity: NonZeroUsize,
) -> (Sampler, Receiver<PendingSample>) {
    let (send, receive) = mpsc::channel(capacity.get());
    (
        Sampler {
            tenant: tenant.into(),
            every,
            skip: 0,
            send,
        },
        receive,
    )
}

pub struct Sampler {
    tenant: String,
    every: NonZeroUsize,
    skip: usize,
    send: Sender<PendingSample>,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SampleStatus {
    Queued,
    Skipped,
    Full,
    Closed,
}

impl Sampler {
    /// A nonblocking handoff. Span payloads and free-form run/thread names are never copied.
    /// Raw input/output live only in the bounded queue and its consuming worker.
    pub fn offer(&mut self, span: &Span, input: Value, output: Value) -> SampleStatus {
        if span.kind != Kind::Run
            || span.tenant != self.tenant
            || span.outcome == Outcome::Cancelled
        {
            return SampleStatus::Skipped;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return SampleStatus::Skipped;
        }
        self.skip = self.every.get() - 1;
        let sample = PendingSample {
            tenant: self.tenant.clone(),
            source: TraceSource {
                trace_id: span.trace_id.clone(),
                span_id: span.span_id.clone(),
            },
            outcome: span.outcome,
            input,
            output,
        };
        match self.send.try_send(sample) {
            Ok(()) => SampleStatus::Queued,
            Err(TrySendError::Full(_)) => SampleStatus::Full,
            Err(TrySendError::Closed(_)) => SampleStatus::Closed,
        }
    }
}

pub struct PendingSample {
    tenant: String,
    source: TraceSource,
    outcome: Outcome,
    input: Value,
    output: Value,
}

/// Only fields returned by the application's explicit redaction policy reach the evaluator.
/// Map sensitive free-form data to reviewed synthetic inputs and reference answers.
pub struct ReviewedSample {
    pub input: Value,
    pub output: Value,
    pub reference: Option<Value>,
}

impl PendingSample {
    pub async fn score(
        self,
        evaluator: &impl Evaluator,
        redact: impl FnOnce(Value, Value) -> Option<ReviewedSample>,
    ) -> Option<OnlineResult> {
        let reviewed = redact(self.input, self.output)?;
        let example = Example {
            id: self.source.span_id.clone(),
            input: reviewed.input,
            reference: reviewed.reference,
            source: Some(self.source),
        };
        let assessment = match self.outcome {
            Outcome::Succeeded => evaluator.evaluate(&example, &reviewed.output).await,
            Outcome::Failed => Assessment::TargetError {
                reason: "observed run failed".into(),
            },
            Outcome::Cancelled => return None,
        };
        Some(OnlineResult {
            tenant: self.tenant,
            example,
            assessment,
            evaluator: evaluator.version(),
        })
    }
}

pub struct OnlineResult {
    tenant: String,
    example: Example,
    assessment: Assessment,
    evaluator: Version,
}
impl OnlineResult {
    pub fn assessment(&self) -> &Assessment {
        &self.assessment
    }
    pub fn evaluator(&self) -> &Version {
        &self.evaluator
    }
    pub fn source(&self) -> Option<&TraceSource> {
        self.example.source.as_ref()
    }

    /// Append a failed target or a score below the passing threshold to a new revision.
    pub fn promote(
        &self,
        dataset: &Dataset,
        id: &str,
        passing: Score,
    ) -> Result<Dataset, EvalError> {
        if self.tenant != dataset.tenant() {
            return Err(EvalError::Invalid("promotion tenant"));
        }
        match self.assessment {
            Assessment::Scored { score } if score < passing => {}
            Assessment::TargetError { .. } => {}
            _ => return Err(EvalError::Invalid("promotion requires a failed result")),
        }
        let mut example = self.example.clone();
        example.id = id.into();
        dataset.append(example)
    }
}
