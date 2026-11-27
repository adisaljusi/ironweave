//! Ask an application-selected classifier and validate its answer before acting on it.
use crate::{Message, ModelError};
use futures_util::future::BoxFuture;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
pub enum AnswerType {
    Binary,
    Category(BTreeSet<String>),
    Ordinal {
        min: i64,
        max: i64,
    },
    /// A normalized rectangle [left, top, right, bottom] with positive area.
    BoundingBox,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Binary(bool),
    Category(String),
    Ordinal(i64),
    BoundingBox([f64; 4]),
}

#[derive(Debug, thiserror::Error)]
pub enum DecisionError {
    #[error("invalid decision domain")]
    Domain,
    #[error("classifier answer outside the requested domain")]
    Answer,
    #[error(transparent)]
    Model(#[from] ModelError),
}

/// The classifier receives only the question, answer domain and supplied evidence.
#[derive(Clone, Copy)]
pub struct DecisionInput<'a> {
    pub question: &'a str,
    pub answer_type: &'a AnswerType,
    pub messages: &'a [Message],
}

/// An application-provided classifier. Return its candidate JSON answer unchanged.
/// Use [`decide`] to obtain a locally checked answer.
///
/// ```
/// use futures_util::future::BoxFuture;
/// use ironweave::{ModelError, decisions::*};
/// use serde_json::{Value, json};
///
/// struct Classifier;
/// impl DecisionModel for Classifier {
///     fn predict<'a>(&'a self, _: DecisionInput<'a>) -> BoxFuture<'a, Result<Value, ModelError>> {
///         Box::pin(async { Ok(json!(3)) })
///     }
/// }
/// # async fn example() -> Result<(), DecisionError> {
/// let answer = decide(&Classifier, DecisionInput {
///     question: "How urgent is the request?",
///     answer_type: &AnswerType::Ordinal { min: 1, max: 3 },
///     messages: &[],
/// }).await?;
/// assert_eq!(answer, Decision::Ordinal(3));
/// # Ok(()) }
/// ```
pub trait DecisionModel: Send + Sync {
    fn predict<'a>(&'a self, input: DecisionInput<'a>) -> BoxFuture<'a, Result<Value, ModelError>>;
}

pub async fn decide(
    model: &dyn DecisionModel,
    input: DecisionInput<'_>,
) -> Result<Decision, DecisionError> {
    match input.answer_type {
        AnswerType::Category(names) if names.is_empty() => return Err(DecisionError::Domain),
        AnswerType::Ordinal { min, max } if min > max => return Err(DecisionError::Domain),
        _ => {}
    }
    let value = model.predict(input).await?;
    let decision = match input.answer_type {
        AnswerType::Binary => value.as_bool().map(Decision::Binary),
        AnswerType::Category(names) => value
            .as_str()
            .filter(|s| names.contains(*s))
            .map(|s| Decision::Category(s.into())),
        AnswerType::Ordinal { min, max } => value
            .as_i64()
            .filter(|n| n >= min && n <= max)
            .map(Decision::Ordinal),
        AnswerType::BoundingBox => serde_json::from_value::<[f64; 4]>(value)
            .ok()
            .filter(|b| b.iter().all(|v| (0.0..=1.0).contains(v)) && b[0] < b[2] && b[1] < b[3])
            .map(Decision::BoundingBox),
    };
    decision.ok_or(DecisionError::Answer)
}
