//! Offline evaluation invokes a host's ordinary target with each example's input.
//! Archives pin the complete dataset, target settings, evaluator and judgments.
mod archive;
mod dataset;
mod evaluation;
pub use archive::Archive;
pub use dataset::{Dataset, Example, TraceSource};
pub use evaluation::*;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EvalError {
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("immutable record already exists with different content")]
    Conflict,
    #[error("comparison requires the same dataset snapshot and evaluator")]
    Incompatible,
    #[error("unsupported evaluation archive format")]
    Format,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub(crate) fn check_id(value: &str) -> Result<(), EvalError> {
    if value.trim().is_empty() || value.len() > 100 {
        return Err(EvalError::Invalid("identifier"));
    }
    Ok(())
}
mod online;
pub use online::*;
mod judge;
pub use judge::ModelJudge;
