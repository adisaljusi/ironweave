use crate::{EvalError, check_id};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceSource {
    pub trace_id: String,
    pub span_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Example {
    pub id: String,
    pub input: Value,
    pub reference: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TraceSource>,
}

/// Examples are versioned together. An experiment retains its entire original snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    tenant: String,
    name: String,
    revision: u64,
    examples: Vec<Example>,
}

impl Example {
    fn normalize_reference(mut self) -> Self {
        self.reference = self.reference.filter(|reference| !reference.is_null());
        self
    }
}

impl Dataset {
    pub fn new(tenant: &str, name: &str, examples: Vec<Example>) -> Result<Self, EvalError> {
        let dataset = Self {
            tenant: tenant.into(),
            name: name.into(),
            revision: 1,
            examples: examples
                .into_iter()
                .map(Example::normalize_reference)
                .collect(),
        };
        dataset.validate()?;
        Ok(dataset)
    }
    pub fn tenant(&self) -> &str {
        &self.tenant
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn examples(&self) -> &[Example] {
        &self.examples
    }

    pub(crate) fn validate(&self) -> Result<(), EvalError> {
        check_id(&self.tenant)?;
        check_id(&self.name)?;
        if self.revision == 0 {
            return Err(EvalError::Invalid("dataset revision"));
        }
        let mut ids = BTreeSet::new();
        for example in &self.examples {
            check_id(&example.id)?;
            if !ids.insert(&example.id) {
                return Err(EvalError::Invalid("duplicate example ID"));
            }
        }
        Ok(())
    }

    /// Append an example while preserving earlier snapshots.
    pub fn append(&self, example: Example) -> Result<Self, EvalError> {
        let mut next = self.clone();
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or(EvalError::Invalid("dataset revision overflow"))?;
        next.examples.push(example.normalize_reference());
        next.validate()?;
        Ok(next)
    }
}
