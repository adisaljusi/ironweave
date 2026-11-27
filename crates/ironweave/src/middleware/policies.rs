use super::*;
use crate::decisions::{AnswerType, DecisionError};
use std::collections::BTreeMap;

/// Select a configured adapter and model ID once per invocation.
pub struct RouteModel {
    classifier: Arc<dyn DecisionModel>,
    question: String,
    routes: BTreeMap<String, Target>,
}
impl RouteModel {
    pub fn new(
        classifier: Arc<dyn DecisionModel>,
        question: &str,
        routes: BTreeMap<String, Target>,
    ) -> Self {
        Self {
            classifier,
            question: question.into(),
            routes,
        }
    }
}
impl Middleware for RouteModel {
    fn before_run<'a>(
        &'a self,
        ctx: &'a PolicyContext,
        call: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        Box::pin(async move {
            let domain = AnswerType::Category(self.routes.keys().cloned().collect());
            let input = DecisionInput {
                question: &self.question,
                answer_type: &domain,
                messages: &call.request.messages,
            };
            let Decision::Category(name) = ctx.decide(self.classifier.as_ref(), input).await?
            else {
                return Err(DecisionError::Answer.into());
            };
            let (model, adapter) = &self.routes[&name];
            call.request.model = model.clone();
            call.adapter = adapter.clone();
            Ok(())
        })
    }
}

/// Require a validated affirmative answer for the matching proposed tool call.
/// The classifier sees the original call ID, tool name, and arguments.
pub struct GuardTool {
    name: String,
    question: String,
    classifier: Arc<dyn DecisionModel>,
}
impl GuardTool {
    pub fn new(name: &str, question: &str, classifier: Arc<dyn DecisionModel>) -> Self {
        Self {
            name: name.into(),
            question: question.into(),
            classifier,
        }
    }
}
impl Middleware for GuardTool {
    fn wrap_tool<'a>(
        &'a self,
        ctx: &'a PolicyContext,
        call: &'a ToolCall<'a>,
        next: ToolNext<'a>,
    ) -> PolicyFuture<'a, ToolOutput> {
        Box::pin(async move {
            if self.name == call.name {
                let evidence = [Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::ToolCall {
                        call_id: call.call_id.into(),
                        name: call.name.into(),
                        arguments: call.arguments.clone(),
                    }],
                }];
                let input = DecisionInput {
                    question: &self.question,
                    answer_type: &AnswerType::Binary,
                    messages: &evidence,
                };
                if ctx.decide(self.classifier.as_ref(), input).await? != Decision::Binary(true) {
                    return Err(ToolError::Denied(call.name.into()).into());
                }
            }
            next.run().await
        })
    }
}

/// Retry transport failures, rate limits, or HTTP 408, 429, 500, 502, 503 and 504.
/// After exhausting primary retries, try the configured fallback once on the same
/// transient errors. Every attempt goes through the remaining wrappers and run budget.
pub struct RetryModel {
    retries: u32,
    fallback: Option<Target>,
}
impl RetryModel {
    pub fn new(retries: u32) -> Self {
        Self {
            retries,
            fallback: None,
        }
    }
    #[must_use]
    pub fn with_fallback(mut self, model: ModelId, adapter: Arc<dyn ModelAdapter>) -> Self {
        self.fallback = Some((model, adapter));
        self
    }
}
fn transient(error: &AgentError) -> bool {
    matches!(
        error,
        AgentError::Model(
            ModelError::Transport
                | ModelError::RateLimited
                | ModelError::ProviderStatus {
                    status: 408 | 429 | 500 | 502 | 503 | 504
                }
        )
    )
}
impl Middleware for RetryModel {
    fn wrap_model<'a>(
        &'a self,
        _: &'a PolicyContext,
        mut call: ModelCall,
        next: ModelNext<'a>,
    ) -> PolicyFuture<'a, ModelResponse> {
        Box::pin(async move {
            for _ in 0..self.retries {
                match next.run(call.clone()).await {
                    Err(err) if transient(&err) => {}
                    result => return result,
                }
            }
            match next.run(call.clone()).await {
                Err(err) if transient(&err) => {
                    let Some((model, adapter)) = &self.fallback else {
                        return Err(err);
                    };
                    call.adapter = adapter.clone();
                    call.request.model = model.clone();
                    next.run(call).await
                }
                result => result,
            }
        })
    }
}
