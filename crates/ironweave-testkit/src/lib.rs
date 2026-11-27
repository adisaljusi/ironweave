//! Credential-free fixtures for model consumers.

use std::sync::atomic::{AtomicUsize, Ordering};

use ironweave_core::{
    ModelAdapter, ModelCapabilities, ModelError, ModelFuture, ModelId, ModelRequest, ModelResponse,
};

/// Replays a response whenever the complete request matches its script.
pub struct ScriptedModel {
    capabilities: ModelCapabilities,
    expected: ModelRequest,
    response: ModelResponse,
    invocations: AtomicUsize,
}

impl ScriptedModel {
    pub const fn new(
        capabilities: ModelCapabilities,
        expected: ModelRequest,
        response: ModelResponse,
    ) -> Self {
        Self {
            capabilities,
            expected,
            response,
            invocations: AtomicUsize::new(0),
        }
    }

    /// Counts all handler invocations, including requests that did not match.
    pub fn invocations(&self) -> usize {
        self.invocations.load(Ordering::Relaxed)
    }
}

impl ModelAdapter for ScriptedModel {
    fn capabilities(&self, model: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        if model != &self.expected.model {
            return Err(ModelError::Adapter(
                "no script configured for this model".into(),
            ));
        }
        Ok(&self.capabilities)
    }

    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            self.invocations.fetch_add(1, Ordering::Relaxed);
            if request != &self.expected {
                return Err(ModelError::Adapter(
                    "request did not match the script".into(),
                ));
            }
            Ok(self.response.clone())
        })
    }
}

#[cfg(feature = "http")]
pub mod http;

#[cfg(feature = "http")]
pub mod model_contract;

#[cfg(feature = "storage")]
pub mod storage_contract;
