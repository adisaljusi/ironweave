//! Host-issued capabilities for keys in an in-memory workspace.
use crate::{ToolDefinition, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, RwLock},
};

/// A caller-owned in-memory workspace. Keys are opaque strings. An installed
/// tool can touch only the explicitly granted keys in this workspace instance.
#[derive(Clone, Default)]
pub struct Workspace {
    entries: Arc<RwLock<BTreeMap<String, String>>>,
}
impl Workspace {
    pub fn put(&self, key: &str, value: &str) -> Result<(), ToolError> {
        self.entries
            .write()
            .map_err(|_| ToolError::Handler("workspace unavailable".into()))?
            .insert(key.into(), value.into());
        Ok(())
    }
    pub fn get(&self, key: &str) -> Result<Option<String>, ToolError> {
        Ok(self
            .entries
            .read()
            .map_err(|_| ToolError::Handler("workspace unavailable".into()))?
            .get(key)
            .cloned())
    }

    /// Install a read tool bound to this store and to the host's exact keys.
    pub fn grant_read<S: Into<String>>(
        &self,
        registry: &mut ToolRegistry,
        keys: impl IntoIterator<Item = S>,
    ) -> Result<(), ToolError> {
        let name = "workspace_read";
        let allowed: BTreeSet<String> = keys.into_iter().map(Into::into).collect();
        let workspace = self.clone();
        registry.register_dynamic(ToolDefinition {
            name: name.into(), description:"Read a document from the assigned workspace".into(),
            parameters:json!({"type":"object","properties":{"key":{"type":"string"}},"required":["key"],"additionalProperties":false}),
            strict:true,
        }, move |_, args, _| {
            let result = granted_key(name, &args, &allowed).and_then(|key| workspace.get(key)?.ok_or_else(|| ToolError::Handler("document missing".into()))).map(ToolOutput::new);
            async move { result }
        })
    }

    /// Install a write tool bound to this store and to the host's exact keys.
    pub fn grant_write<S: Into<String>>(
        &self,
        registry: &mut ToolRegistry,
        keys: impl IntoIterator<Item = S>,
    ) -> Result<(), ToolError> {
        let name = "workspace_write";
        let allowed: BTreeSet<String> = keys.into_iter().map(Into::into).collect();
        let workspace = self.clone();
        registry.register_dynamic(ToolDefinition {
            name: name.into(), description:"Offload a document to the assigned workspace".into(),
            parameters:json!({"type":"object","properties":{"key":{"type":"string"},"value":{"type":"string"}},"required":["key","value"],"additionalProperties":false}),
            strict:true,
        }, move |_, args, _| {
            let result = granted_key(name, &args, &allowed).and_then(|key| {
                let value = args["value"].as_str().ok_or_else(|| ToolError::Arguments(name.into()))?;
                workspace.put(key, value)
            }).map(|()| ToolOutput::new("saved"));
            async move { result }
        })
    }
}

fn granted_key<'a>(
    name: &str,
    args: &'a Value,
    keys: &BTreeSet<String>,
) -> Result<&'a str, ToolError> {
    let key = args["key"]
        .as_str()
        .ok_or_else(|| ToolError::Arguments(name.into()))?;
    if keys.contains(key) {
        Ok(key)
    } else {
        Err(ToolError::Denied(name.into()))
    }
}
