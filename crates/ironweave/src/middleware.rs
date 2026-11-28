//! Ordered, invocation-local policy for the graph-backed agent.
mod allowance;
pub use allowance::PolicyContext;
mod history;
mod policies;
use crate::{
    agent::{AgentError, RunIdentity, RunStatus, model::invoke_once},
    decisions::{self, Decision, DecisionInput, DecisionModel},
    *,
};
use futures_util::future::BoxFuture;
pub use history::{RedactText, SummarizeHistory};
use ironweave_runtime::NodeContext;
pub use policies::*;
use serde_json::Value;
use std::sync::Arc;

type Target = (ModelId, Arc<dyn ModelAdapter>);

pub type PolicyFuture<'a, T> = BoxFuture<'a, Result<T, AgentError>>;

#[derive(Clone)]
pub struct ModelCall {
    pub request: ModelRequest,
    pub adapter: Arc<dyn ModelAdapter>,
}

pub struct ToolCall<'a> {
    pub name: &'a str,
    pub call_id: &'a str,
    pub arguments: &'a Value,
}

/// Run and model entry hooks execute in registration order. Exit hooks execute in reverse.
/// A wrapper can await its continuation and inspect success or failure. Model retries
/// consume the shared call budget. A tool continuation can be consumed only once.
/// Registered middleware objects may be shared by concurrent runs. Mutable grants
/// and counters belong to the supplied [`PolicyContext`]. Changes in `before_run`
/// set the run's request template. Edits in `before_model` apply to that model step.
/// Tool selection can only narrow for the rest of the invocation.
///
/// ```
/// use ironweave::middleware::{Middleware, ModelCall, PolicyContext, PolicyFuture};
/// struct ReadOnly;
/// impl Middleware for ReadOnly {
///     fn before_run<'a>(&'a self, ctx: &'a PolicyContext, _: &'a mut ModelCall) -> PolicyFuture<'a, ()> {
///         ctx.retain_tools(|name| name == "lookup");
///         Box::pin(async { Ok(()) })
///     }
/// }
/// ```
pub trait Middleware: Send + Sync {
    fn before_run<'a>(
        &'a self,
        _: &'a PolicyContext,
        _: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn after_run(&self, _: &PolicyContext, _: &RunStatus) {}
    fn before_model<'a>(
        &'a self,
        _: &'a PolicyContext,
        _: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn after_model(&self, _: &PolicyContext, _: &mut Result<ModelResponse, AgentError>) {}
    fn wrap_model<'a>(
        &'a self,
        _: &'a PolicyContext,
        call: ModelCall,
        next: ModelNext<'a>,
    ) -> PolicyFuture<'a, ModelResponse> {
        next.run(call)
    }
    fn wrap_tool<'a>(
        &'a self,
        _: &'a PolicyContext,
        _: &'a ToolCall<'a>,
        next: ToolNext<'a>,
    ) -> PolicyFuture<'a, ToolOutput> {
        next.run()
    }
}

#[derive(Clone, Copy)]
pub struct ModelNext<'a> {
    pub(crate) ctx: &'a PolicyContext,
    pub(crate) rest: &'a [Arc<dyn Middleware>],
    pub(crate) node: &'a NodeContext<Value>,
}
impl<'a> ModelNext<'a> {
    pub fn run(self, mut call: ModelCall) -> PolicyFuture<'a, ModelResponse> {
        Box::pin(async move {
            let ctx = self.ctx;
            ctx.apply_selection(&mut call.request);
            if let Some((layer, rest)) = self.rest.split_first() {
                return layer.wrap_model(ctx, call, Self { rest, ..self }).await;
            }
            let attempt = ctx.reserve_model().await?;
            ctx.apply_selection(&mut call.request);
            Ok(invoke_once(self.node, &call, attempt).await?)
        })
    }
}

pub struct ToolNext<'a> {
    pub(crate) ctx: &'a PolicyContext,
    pub(crate) rest: &'a [Arc<dyn Middleware>],
    pub(crate) dispatch: PreparedTool,
    pub(crate) charged: bool,
    pub(crate) node: &'a NodeContext<Value>,
    pub(crate) call: &'a ToolCall<'a>,
}
impl<'a> ToolNext<'a> {
    pub fn run(self) -> PolicyFuture<'a, ToolOutput> {
        Box::pin(async move {
            let ctx = self.ctx;
            if let Some((layer, rest)) = self.rest.split_first() {
                return layer.wrap_tool(ctx, self.call, Self { rest, ..self }).await;
            }
            if self.charged {
                ctx.check_tool(self.call.name)?;
            } else {
                ctx.reserve_tool(self.call.name).await?;
            }
            self.node
                .progress
                .emit(serde_json::json!({"kind":"tool_started","call_id":self.call.call_id}));
            let timer = self
                .node
                .diagnostics
                .start(|| ironweave_runtime::Operation::Tool {
                    name: self.call.name.to_owned(),
                    call_id: self.call.call_id.to_owned(),
                });
            let result = (self.dispatch)().await;
            timer.finish(if result.is_ok() {
                ironweave_runtime::OperationOutcome::Succeeded
            } else {
                ironweave_runtime::OperationOutcome::Failed
            });
            let result = result?;
            self.node.progress.emit(serde_json::json!({"kind":"tool_result","call_id":self.call.call_id,"output":result.output}));
            Ok(result)
        })
    }
}
