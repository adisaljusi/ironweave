//! A host answers a versioned graph interrupt while the originating MCP session is live.
use crate::{McpError, Server, transport::Request};
use ironweave_core::SchemaValidator;
use ironweave_runtime::{
    Checkpoint, CheckpointStore, Decision, GraphVersion, ProposedCall, RecoveryError, Review,
    ThreadKey,
};
use rmcp::model::{CreateElicitationResult, ElicitationAction};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::mpsc;

pub enum FormDecision {
    Accept(Value),
    Decline,
    Cancel,
}

pub struct Elicitations<S> {
    store: Arc<S>,
    owner: ThreadKey,
    run: String,
    graph: GraphVersion,
    inbox: mpsc::Sender<Form<S>>,
}

impl<S: CheckpointStore> Elicitations<S> {
    /// Bind registrations to this host's run. Dropping the inbox rejects subsequent
    /// elicitations. A pending form is valid only on its original live transport.
    pub fn new(store: Arc<S>, run: &Checkpoint) -> (Arc<Self>, mpsc::Receiver<Form<S>>) {
        let (inbox, receiver) = mpsc::channel(1);
        (
            Arc::new(Self {
                store,
                owner: run.owner.clone(),
                run: run.run.clone(),
                graph: run.graph.clone(),
                inbox,
            }),
            receiver,
        )
    }
    pub(crate) async fn active(&self, call: &ProposedCall) -> Result<Checkpoint, McpError> {
        let current = self.store.resume(&self.owner, &self.graph).await?;
        if current.run != self.run
            || current.cancelled
            || current.completed.contains_key(&call.id)
            || current.interrupt.is_some()
            || current.effects.contains_key(&call.id)
        {
            return Err(RecoveryError::Conflict.into());
        }
        Ok(current)
    }

    /// Retire an unanswered question if its peer closes the call or its deadline expires.
    pub(crate) async fn retire(&self, review: &Review) -> Result<bool, McpError> {
        let current = self.store.load(&self.owner).await?;
        if current.interrupt.as_ref() != Some(review) || current.cancelled {
            return Ok(false);
        }
        let next = current.decide(review, Decision::Reject("MCP call closed".into()), |v| {
            Ok(v.clone())
        })?;
        self.store
            .compare_and_swap(&self.owner, current.revision, &next)
            .await?;
        Ok(true)
    }

    pub(crate) async fn present(
        &self,
        server: &Server,
        call: &ProposedCall,
        wire: Request,
    ) -> Result<Review, McpError> {
        let schema = Value::Object(wire.form.requested_schema.clone());
        let properties = schema["properties"]
            .as_object()
            .filter(|props| {
                schema["type"] == "object"
                    && props.values().all(|p| {
                        matches!(
                            p["type"].as_str(),
                            Some("string" | "integer" | "number" | "boolean")
                        )
                    })
            })
            .ok_or_else(|| {
                McpError::Schema("expected a flat MCP form with primitive properties".into())
            })?;
        if let Some(required) = schema["required"].as_array() {
            if !required
                .iter()
                .all(|v| v.as_str().is_some_and(|key| properties.contains_key(key)))
            {
                return Err(McpError::Schema("required form field is undeclared".into()));
            }
        }
        let validator =
            SchemaValidator::new(&schema).map_err(|e| McpError::Schema(e.to_string()))?;
        let slot = self.inbox.reserve().await.map_err(|_| McpError::Closed)?;
        let current = self.active(call).await?;
        let next = current.request_review(wire.id.clone(), call.clone())?;
        let review = next.interrupt.clone().ok_or(RecoveryError::Conflict)?;
        self.store
            .compare_and_swap(&self.owner, current.revision, &next)
            .await?;
        slot.send(Form {
            server: server.clone(),
            message: wire.form.message,
            schema,
            validator,
            review: review.clone(),
            store: self.store.clone(),
            reply: Some(wire.reply),
        });
        Ok(review)
    }
}

/// A request from the peer and the review the host must display alongside it.
/// Invalid submissions leave the same review available for correction.
pub struct Form<S> {
    server: Server,
    message: String,
    schema: Value,
    validator: SchemaValidator,
    review: Review,
    store: Arc<S>,
    reply: Option<tokio::sync::oneshot::Sender<Result<CreateElicitationResult, rmcp::ErrorData>>>,
}
impl<S: CheckpointStore> Form<S> {
    pub fn review(&self) -> &Review {
        &self.review
    }
    pub fn server(&self) -> &Server {
        &self.server
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn schema(&self) -> &Value {
        &self.schema
    }
    pub async fn respond(
        &mut self,
        reviewed: &Review,
        choice: FormDecision,
    ) -> Result<(), McpError> {
        if reviewed != &self.review {
            return Err(RecoveryError::Conflict.into());
        }
        if self.reply.as_ref().is_none_or(|tx| tx.is_closed()) {
            return Err(McpError::Closed);
        }
        let (decision, action, content) = match choice {
            FormDecision::Accept(value) => {
                self.validator
                    .validate(&value)
                    .map_err(|e| RecoveryError::Invalid(e.to_string()))?;
                if !value
                    .as_object()
                    .is_some_and(|o| o.keys().all(|k| self.schema["properties"].get(k).is_some()))
                {
                    return Err(RecoveryError::Invalid("undeclared form field".into()).into());
                }
                (
                    Decision::Answer(value.clone()),
                    ElicitationAction::Accept,
                    Some(value),
                )
            }
            FormDecision::Decline => (
                Decision::Reject("declined".into()),
                ElicitationAction::Decline,
                None,
            ),
            FormDecision::Cancel => (
                Decision::Reject("cancelled".into()),
                ElicitationAction::Cancel,
                None,
            ),
        };
        let current = self.store.load(&reviewed.owner).await?;
        let next = current.decide(reviewed, decision, |v| Ok(v.clone()))?;
        self.store
            .compare_and_swap(&reviewed.owner, current.revision, &next)
            .await?;
        self.reply
            .take()
            .ok_or(McpError::Closed)?
            .send(Ok(CreateElicitationResult { action, content }))
            .map_err(|_| McpError::Closed)
    }
}
