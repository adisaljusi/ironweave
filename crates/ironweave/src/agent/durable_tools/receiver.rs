use super::*;
use ironweave_runtime::{EffectReceiver, Intent, ReceiverReply, StoreResult};

pub(super) struct Receiver<'a> {
    pub tools: &'a ToolRegistry,
    pub context: &'a ToolContext,
    pub policy: &'a PolicyContext,
    pub layers: &'a [Arc<dyn Middleware>],
    pub node: &'a NodeContext<Value>,
    pub keyed: bool,
}
impl EffectReceiver for Receiver<'_> {
    fn effective_grants(&self) -> Option<ironweave_runtime::AgentAllowance> {
        Some(self.policy.snapshot())
    }
    fn keyed(&self) -> bool {
        self.keyed
    }
    async fn receipt(&self, _: &str) -> StoreResult<Option<Value>> {
        Ok(None)
    }
    async fn dispatch(&self, intent: &Intent) -> StoreResult<ReceiverReply> {
        let proposal = &intent.call;
        let id = proposal
            .provider_call_id
            .as_deref()
            .ok_or(RecoveryError::Incompatible)?;
        let progress = self.node.progress.clone();
        let progress_id = id.to_owned();
        let context = self
            .context
            .clone()
            .with_operation(ToolOperation {
                operation_key: intent.operation_key.clone(),
                call_id: proposal.id.clone(),
                provider_call_id: id.into(),
                arguments: proposal.arguments.clone(),
                resource_version: proposal.resource_version,
            })
            .with_progress(move |data| {
                progress.emit(json!({"kind":"tool_progress","call_id":progress_id,"data":data}))
            });
        let dispatch = self
            .tools
            .prepare(id, &proposal.tool, proposal.arguments.clone(), context)
            .map_err(|e| RecoveryError::Invalid(e.to_string()))?;
        let call = ToolCall {
            name: &proposal.tool,
            call_id: id,
            arguments: &proposal.arguments,
        };
        match (ToolNext {
            ctx: self.policy,
            rest: self.layers,
            dispatch,
            node: self.node,
            call: &call,
            charged: true,
        })
        .run()
        .await
        {
            Ok(output) => Ok(ReceiverReply::Accepted(json!(output))),
            Err(AgentError::Tool(ToolError::VersionChanged(version))) => {
                Ok(ReceiverReply::VersionChanged(version))
            }
            Err(error) => Err(RecoveryError::Receiver(error.to_string())),
        }
    }
}
