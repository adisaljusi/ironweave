use super::{Budget, HarnessError};
use crate::{ContentBlock, Message, ModelId, ModelRequest, Role, ToolContext, agent::Agent};
use std::collections::BTreeMap;

type Loader = Box<dyn Fn() -> Result<String, HarnessError> + Send + Sync>;

/// Agent, prompt and host-issued tool grants available to one route.
pub struct Specialist {
    pub(super) agent: Agent,
    pub(super) context: ToolContext,
    model: ModelId,
    prompt: String,
    instructions: BTreeMap<String, Loader>,
}
impl Specialist {
    pub fn new(agent: Agent, model: ModelId, prompt: &str, context: ToolContext) -> Self {
        Self {
            agent,
            model,
            prompt: prompt.into(),
            context,
            instructions: BTreeMap::new(),
        }
    }
    /// Resolve the instruction only on a turn which explicitly requests its name.
    #[must_use]
    pub fn with_instruction(
        mut self,
        name: &str,
        load: impl Fn() -> Result<String, HarnessError> + Send + Sync + 'static,
    ) -> Self {
        self.instructions.insert(name.into(), Box::new(load));
        self
    }
    pub(super) fn request(&self, assignment: &Assignment) -> Result<ModelRequest, HarnessError> {
        let system = |text: String| Message {
            role: Role::System,
            content: vec![ContentBlock::Text(text)],
        };
        let mut messages = vec![system(self.prompt.clone())];
        if let Some(name) = &assignment.instruction {
            let load = self
                .instructions
                .get(name)
                .ok_or_else(|| HarnessError::Instruction(name.clone()))?;
            messages.push(system(load()?));
        }
        messages.push(Message::user(&assignment.input));
        Ok(ModelRequest {
            model: self.model.clone(),
            messages,
            options: Default::default(),
        })
    }
}

/// The entire context and bounded call allowance delegated for this turn.
pub struct Assignment {
    pub specialist: String,
    pub input: String,
    pub budget: Budget,
    pub instruction: Option<String>,
}
impl Assignment {
    pub fn new(specialist: &str, input: &str, budget: Budget) -> Self {
        Self {
            specialist: specialist.into(),
            input: input.into(),
            budget,
            instruction: None,
        }
    }
}
