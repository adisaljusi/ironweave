//! Host registration for named agent definitions. The API uses metadata while workers bind executable agents.
use crate::workload::Workload;
use ironweave::{
    Message, ModelId,
    agent::{AgentConfig, AgentDefinition, AgentError},
};
use ironweave_runtime::{Checkpoint, GraphVersion, RecoveryError, StoreResult};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    sync::Arc,
};

#[derive(Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub(super) struct Selector {
    name: String,
    version: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    pub messages: Vec<Message>,
}

pub(super) struct Registered {
    pub definition: AgentDefinition,
    pub model: ModelId,
    pub config: Box<dyn Fn(&Checkpoint) -> AgentConfig + Send + Sync>,
}
#[derive(Default)]
pub struct Registry {
    agents: BTreeMap<Selector, Registered>,
    pub(super) default: Option<Arc<dyn Workload>>,
}
impl Registry {
    pub fn new() -> Self {
        Self::default()
    }
    #[must_use]
    pub fn with_default(mut self, workload: Arc<dyn Workload>) -> Self {
        self.default = Some(workload);
        self
    }
    pub fn register(
        &mut self,
        definition: AgentDefinition,
        model: ModelId,
        config: impl Fn(&Checkpoint) -> AgentConfig + Send + Sync + 'static,
    ) -> StoreResult<()> {
        if !definition.has_review_tools()
            || definition.name().is_empty()
            || definition.version().is_empty()
        {
            return Err(RecoveryError::Invalid(
                "registration requires a name, version and tool metadata".into(),
            ));
        }
        let selector = Selector {
            name: definition.name().into(),
            version: definition.version().into(),
        };
        match self.agents.entry(selector) {
            Entry::Occupied(_) => Err(RecoveryError::Conflict),
            Entry::Vacant(slot) => {
                slot.insert(Registered {
                    definition,
                    model,
                    config: Box::new(config),
                });
                Ok(())
            }
        }
    }
    pub(super) fn select(&self, selector: &Selector) -> StoreResult<&Registered> {
        self.agents.get(selector).ok_or(RecoveryError::Incompatible)
    }
    pub(super) fn resolve(&self, graph: &GraphVersion) -> Option<&Registered> {
        self.agents
            .values()
            .find(|h| h.definition.graph_version() == graph)
    }
}
pub(super) fn agent_error(error: AgentError) -> RecoveryError {
    match error {
        AgentError::Recovery(e) => e,
        other => RecoveryError::Invalid(other.to_string()),
    }
}
