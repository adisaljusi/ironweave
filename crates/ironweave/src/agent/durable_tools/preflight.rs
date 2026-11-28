use super::*;

/// Validate every unfinished sibling before entering any handler or publishing a review.
pub(super) struct Batch<'a> {
    pub cp: &'a Checkpoint,
    pub tools: &'a ToolRegistry,
    pub context: &'a ToolContext,
    pub policy: &'a PolicyContext,
}

pub(super) struct Proposal<'a> {
    pub id: String,
    pub provider_id: &'a String,
    pub name: &'a String,
    pub args: &'a Value,
    pub resource_version: Option<u64>,
}

impl Batch<'_> {
    pub fn prepare<'a>(
        &self,
        message: &'a Message,
        turn: u64,
    ) -> Result<Vec<Proposal<'a>>, AgentError> {
        let mut proposals = Vec::new();
        for (index, block) in message.content.iter().enumerate() {
            let ContentBlock::ToolCall {
                call_id,
                name,
                arguments,
            } = block
            else {
                continue;
            };
            let id = json!([self.cp.run, turn, index, call_id]).to_string();
            let complete = self.cp.completed.contains_key(&id);
            let effect = self.cp.effects.get(&id);
            if !complete {
                let args = match effect {
                    Some(Effect::Ready(call)) => &call.arguments,
                    Some(Effect::Dispatched(intent)) => &intent.call.arguments,
                    _ => arguments,
                };
                self.policy.check_tool(name)?;
                drop(
                    self.tools
                        .prepare(call_id, name, args.clone(), self.context.clone())?,
                );
            }
            let resource_version = if !complete && effect.is_none() {
                self.tools
                    .policy(name)?
                    .resource_version
                    .as_ref()
                    .map(|version| version(arguments, self.context))
                    .transpose()?
            } else {
                None
            };
            proposals.push(Proposal {
                id,
                provider_id: call_id,
                name,
                args: arguments,
                resource_version,
            });
        }
        Ok(proposals)
    }
}
