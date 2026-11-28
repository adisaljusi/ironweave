use super::*;

impl AgentDefinition {
    /// Seed a fresh submitted run with the completed thread's conversation and caller messages.
    /// Only host metadata supplies the initial model, budgets and tools.
    pub fn initialize_input(
        &self,
        cp: &mut Checkpoint,
        messages: Vec<Message>,
        model: &ModelId,
        config: &AgentConfig,
    ) -> Result<(), AgentError> {
        if cp.graph != self.graph {
            return Err(RecoveryError::Incompatible.into());
        }
        if cp.run != config.identity.run
            || cp.owner.thread != config.identity.thread
            || cp.step != 0
            || cp.next != ["model"]
        {
            return Err(RecoveryError::Conflict.into());
        }
        if messages.is_empty()
            || messages.iter().any(|message| {
                message.role != Role::User
                    || message.content.is_empty()
                    || message.content.iter().any(|block| {
                        !matches!(block, ContentBlock::Text(_) | ContentBlock::Image { .. })
                    })
            })
        {
            return Err(RecoveryError::Invalid(
                "expected user messages containing text or images".into(),
            )
            .into());
        }
        let registry = self
            .review_tools
            .as_ref()
            .ok_or(RecoveryError::Incompatible)?()?;
        let mut conversation = if cp.state.is_empty() {
            Vec::new()
        } else {
            AgentOutcome::read(&cp.state)?.messages
        };
        conversation.extend(messages);
        let mut request = ModelRequest {
            model: model.clone(),
            messages: conversation,
            options: ModelOptions {
                tools: registry.definitions(&config.context),
                ..ModelOptions::default()
            },
        };
        seed(cp, &mut request, config);
        Ok(())
    }
}

pub(super) fn seed(cp: &mut Checkpoint, request: &mut ModelRequest, config: &AgentConfig) {
    cp.bookkeeping = Some(ironweave_runtime::AgentBookkeeping::V1(
        PolicyContext::new(config, &request.options.tools).snapshot(),
    ));
    cp.parent.clone_from(&config.identity.parent);
    cp.state = initial(request);
    cp.state.insert("request".into(), Template::save(request));
}
