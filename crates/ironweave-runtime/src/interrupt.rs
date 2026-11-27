//! A decision identifies the exact, versioned call shown to the reviewer.
use crate::{Checkpoint, Effect, RecoveryError, StoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedCall {
    pub id: String,
    pub tool: String,
    pub arguments: Value,
    pub resource_version: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub owner: crate::ThreadKey,
    pub run: String,
    pub interrupt: String,
    pub revision: u64,
    pub call: ProposedCall,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Approve,
    Edit(Value),
    Reject(String),
    Answer(Value),
    ExternalResult(Value),
}
impl Checkpoint {
    pub fn request_review(&self, id: impl Into<String>, call: ProposedCall) -> StoreResult<Self> {
        if self.cancelled
            || self.interrupt.is_some()
            || self.completed.contains_key(&call.id)
            || self.effects.contains_key(&call.id)
        {
            return Err(RecoveryError::Conflict);
        }
        let mut next = self.advance()?;
        next.interrupt = Some(Review {
            owner: self.owner.clone(),
            run: self.run.clone(),
            interrupt: id.into(),
            revision: next.revision,
            call,
        });
        Ok(next)
    }
    /// The host validates and canonicalizes arguments with the tool's own contract.
    pub fn decide(
        &self,
        reviewed: &Review,
        choice: Decision,
        validate: impl FnOnce(&Value) -> StoreResult<Value>,
    ) -> StoreResult<Self> {
        if self.cancelled
            || self.owner != reviewed.owner
            || self.run != reviewed.run
            || self.revision != reviewed.revision
            || self.interrupt.as_ref() != Some(reviewed)
        {
            return Err(RecoveryError::Conflict);
        }
        let mut next = self.advance()?;
        let mut call = reviewed.call.clone();
        match choice {
            Decision::Reject(reason) => {
                next.completed.insert(call.id, json!({"rejected":reason}));
            }
            Decision::Answer(answer) | Decision::ExternalResult(answer) => {
                next.completed.insert(call.id, answer);
            }
            Decision::Approve | Decision::Edit(_) => {
                let args = match choice {
                    Decision::Edit(ref arguments) => arguments,
                    _ => &call.arguments,
                };
                call.arguments = validate(args)?;
                next.effects.insert(call.id.clone(), Effect::Ready(call));
            }
        }
        next.interrupt = None;
        Ok(next)
    }
}
