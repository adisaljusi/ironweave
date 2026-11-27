//! OpenAI Responses over an injected HTTP client. Requests run on the caller's executor.

mod framing;
mod request;
mod response;
mod streaming;

use ironweave_core::{
    ModelAdapter, ModelCapabilities, ModelError, ModelFuture, ModelId, ModelRequest,
};
use reqwest::{
    Client, StatusCode, Url,
    header::{ACCEPT, AUTHORIZATION, HeaderValue},
};
use response::{Response, invalid};
use serde_json::Value;
use std::{fmt, time::Duration};

/// Host configuration for a single model deployment. Supply the capabilities verified for
/// that deployment. A request selecting a different model fails before an HTTP connection.
///
/// ```
/// use ironweave_core::{ModelCapabilities, ModelId};
/// use ironweave_openai::{OpenAiResponses, ResponsesConfig};
/// # fn main() -> Result<(), ironweave_core::ModelError> {
/// let config = ResponsesConfig {
///     endpoint: "https://api.openai.com/v1/responses",
///     api_key: "dummy-example-credential",
///     model: ModelId::from_config(Some("gpt-4.1"))?,
///     capabilities: ModelCapabilities::text_only(),
/// };
/// let adapter = OpenAiResponses::new(reqwest::Client::new(), config)?;
/// # Ok(())
/// # }
/// ```
pub struct ResponsesConfig<'a> {
    pub endpoint: &'a str,
    pub api_key: &'a str,
    pub model: ModelId,
    pub capabilities: ModelCapabilities,
}

/// A pooled Responses client. The endpoint is the full create-response URL.
#[derive(Clone)]
pub struct OpenAiResponses {
    client: Client,
    endpoint: Url,
    authorization: HeaderValue,
    model: ModelId,
    capabilities: ModelCapabilities,
}

impl fmt::Debug for OpenAiResponses {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenAiResponses").finish_non_exhaustive()
    }
}

impl OpenAiResponses {
    /// Builds a client for the supported Responses wire capabilities. The host supplies a
    /// verified HTTPS endpoint (or a loopback HTTP endpoint for tests) and bearer credential.
    pub fn new(client: Client, config: ResponsesConfig<'_>) -> Result<Self, ModelError> {
        let ResponsesConfig {
            endpoint,
            api_key,
            model,
            capabilities,
        } = config;
        if api_key.trim().is_empty() {
            return Err(ModelError::MissingConfiguration { field: "api_key" });
        }
        let endpoint = Url::parse(endpoint).map_err(|_| ModelError::InvalidRequest {
            reason: "invalid OpenAI endpoint",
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
                reason: "invalid OpenAI endpoint",
            });
        }
        let mut authorization =
            HeaderValue::from_str(&format!("Bearer {api_key}")).map_err(|_| {
                ModelError::InvalidRequest {
                    reason: "invalid bearer credential",
                }
            })?;
        authorization.set_sensitive(true);
        Ok(Self {
            client,
            endpoint,
            authorization,
            model,
            capabilities,
        })
    }

    async fn send(
        &self,
        body: Value,
        accept: &'static str,
    ) -> Result<reqwest::Response, ModelError> {
        let response = self
            .client
            .post(self.endpoint.clone())
            .timeout(Duration::from_secs(120))
            .header(AUTHORIZATION, self.authorization.clone())
            .header(ACCEPT, accept)
            .json(&body)
            .send()
            .await
            .map_err(|_| ModelError::Transport)?;
        match response.status() {
            StatusCode::TOO_MANY_REQUESTS => Err(ModelError::RateLimited),
            status if status.is_success() => Ok(response),
            status => Err(ModelError::ProviderStatus {
                status: status.as_u16(),
            }),
        }
    }
}

impl ModelAdapter for OpenAiResponses {
    fn stream<'a>(
        &'a self,
        request: &'a ModelRequest,
    ) -> Result<ironweave_core::ModelStream<'a>, ModelError> {
        streaming::open(self, request)
    }

    fn capabilities(&self, model: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        if model != &self.model {
            return Err(ModelError::InvalidRequest {
                reason: "model is not configured for this endpoint",
            });
        }
        Ok(&self.capabilities)
    }

    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            let body = request::encode(request, false)?;
            let mut response = self.send(body, "application/json").await?;
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| ModelError::Transport)? {
                if bytes.len().saturating_add(chunk.len()) > 16 * 1024 * 1024 {
                    return Err(invalid("response exceeds buffer limit"));
                }
                bytes.extend_from_slice(&chunk);
            }
            let decoded: Response =
                serde_json::from_slice(&bytes).map_err(|_| invalid("malformed response JSON"))?;
            decoded.finish()
        })
    }
}
