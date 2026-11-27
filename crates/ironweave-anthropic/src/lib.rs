//! Anthropic Messages, pinned to the `2023-06-01` API version.
//!
//! The host supplies an endpoint, model capabilities and a configured HTTP client builder.
//! Redirects are disabled to keep the API key on the configured endpoint. Dropping the
//! response stream releases its HTTP request. Calls without a token budget use 1024 tokens.
//!
//! Put native request properties, including server tool definitions, in
//! `ModelOptions::provider_options["anthropic"]`. The response metadata at `"anthropic"`
//! retains the message ID, stop reason, native usage and extra properties. Native text and
//! tool-call fields beyond the portable representation are stored in `block_fields` with their
//! original block index. Provider-specific
//! blocks and server tool results retain their wire representation for the next turn.
//!
//! ```
//! use ironweave_anthropic::{AnthropicMessages, MessagesConfig};
//! use ironweave_core::{ModelCapabilities, ModelId};
//! # fn main() -> Result<(), ironweave_core::ModelError> {
//! let config = MessagesConfig {
//!     endpoint: "https://api.anthropic.com/v1/messages",
//!     api_key: "example-only",
//!     model: ModelId::from_config(Some("claude-sonnet-4-5"))?,
//!     capabilities: ModelCapabilities::text_only(),
//! };
//! let model = AnthropicMessages::new(reqwest::Client::builder(), config)?;
//! # Ok(())
//! # }
//! ```
mod request;
mod response;
mod streaming;

use ironweave_core::{
    ModelAdapter, ModelCapabilities, ModelError, ModelFuture, ModelId, ModelRequest, ModelStream,
};
use reqwest::{Client, ClientBuilder, StatusCode, Url, header::HeaderValue};
use serde_json::Value;
use std::{fmt, time::Duration};

const BUFFER_LIMIT: usize = 16 * 1024 * 1024;

pub struct MessagesConfig<'a> {
    /// Full Messages create endpoint.
    pub endpoint: &'a str,
    pub api_key: &'a str,
    pub model: ModelId,
    pub capabilities: ModelCapabilities,
}

#[derive(Clone)]
pub struct AnthropicMessages {
    endpoint: Url,
    client: Client,
    key: HeaderValue,
    model: ModelId,
    capabilities: ModelCapabilities,
}

impl fmt::Debug for AnthropicMessages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnthropicMessages").finish_non_exhaustive()
    }
}

impl AnthropicMessages {
    pub fn new(builder: ClientBuilder, config: MessagesConfig<'_>) -> Result<Self, ModelError> {
        if config.api_key.trim().is_empty() {
            return Err(ModelError::MissingConfiguration { field: "api_key" });
        }
        let mut key =
            HeaderValue::from_str(config.api_key).map_err(|_| ModelError::InvalidRequest {
                reason: "invalid Anthropic credential",
            })?;
        key.set_sensitive(true);
        let endpoint = Url::parse(config.endpoint).map_err(|_| ModelError::InvalidRequest {
            reason: "invalid Messages endpoint",
        })?;
        let loopback = endpoint.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if !(endpoint.scheme() == "https" || endpoint.scheme() == "http" && loopback)
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
        {
            return Err(ModelError::InvalidRequest {
                reason: "invalid Messages endpoint",
            });
        }
        let client = builder
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ModelError::Transport)?;
        Ok(Self {
            endpoint,
            client,
            key,
            model: config.model,
            capabilities: config.capabilities,
        })
    }
    async fn send(
        &self,
        body: Value,
        accept: &'static str,
    ) -> Result<reqwest::Response, ModelError> {
        let reply = self
            .client
            .post(self.endpoint.clone())
            .timeout(Duration::from_secs(120))
            .header("x-api-key", self.key.clone())
            .header("anthropic-version", "2023-06-01")
            .header("accept", accept)
            .json(&body)
            .send()
            .await
            .map_err(|_| ModelError::Transport)?;
        match reply.status() {
            StatusCode::TOO_MANY_REQUESTS => Err(ModelError::RateLimited),
            status if status.is_success() => Ok(reply),
            status => Err(ModelError::ProviderStatus {
                status: status.as_u16(),
            }),
        }
    }
}
impl ModelAdapter for AnthropicMessages {
    fn capabilities(&self, model: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        if &self.model != model {
            return Err(ModelError::InvalidRequest {
                reason: "model is not configured for this endpoint",
            });
        }
        Ok(&self.capabilities)
    }
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            let body = request::encode(request, false)?;
            let mut reply = self.send(body, "application/json").await?;
            let mut bytes = Vec::new();
            while let Some(chunk) = reply.chunk().await.map_err(|_| ModelError::Transport)? {
                if bytes.len().saturating_add(chunk.len()) > BUFFER_LIMIT {
                    return Err(response::invalid("response exceeds buffer limit"));
                }
                bytes.extend_from_slice(&chunk);
            }
            let value = serde_json::from_slice(&bytes)
                .map_err(|_| response::invalid("malformed response JSON"))?;
            response::finish(value)
        })
    }
    fn stream<'a>(&'a self, request: &'a ModelRequest) -> Result<ModelStream<'a>, ModelError> {
        streaming::open(self, request)
    }
}
