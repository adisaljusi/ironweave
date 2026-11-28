//! Asynchronous client for the v1 Agent Server protocol.
mod output;
pub use output::LiveOutput;
mod watch;
pub use watch::{Event, Snapshot, Update};

use reqwest::{Method, RequestBuilder, Response, Url, header::HeaderValue};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{env, time::Duration};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid endpoint, credential, or client configuration")]
    Configuration,
    #[error("invalid request")]
    InvalidRequest,
    #[error("unauthorized")]
    Unauthorized,
    #[error("resource not found")]
    NotFound,
    #[error("revision, decision, or idempotency conflict")]
    Conflict,
    #[error("server returned HTTP {0}")]
    Http(u16),
    #[error("cannot communicate with the server")]
    Transport(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("invalid server response")]
    Protocol,
}

fn transport(error: reqwest::Error) -> Error {
    Error::Transport(Box::new(error.without_url()))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Thread {
    pub thread: String,
    pub revision: u64,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Queued,
    Running,
    Paused,
    Completed,
    Cancelled,
    Failed,
}

impl RunStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RunRecord {
    pub tenant: String,
    pub thread: String,
    pub run: String,
    pub status: RunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_reason: Option<String>,
    pub revision: u64,
    pub epoch: u64,
}

#[derive(Debug, Serialize)]
pub enum Decision {
    Approve,
    Edit(Value),
    Reject(String),
}

/// Cloning a client reuses its HTTP connection pool.
#[derive(Clone)]
pub struct RemoteClient {
    http: reqwest::Client,
    origin: Url,
    authorization: HeaderValue,
}

impl RemoteClient {
    /// The endpoint is an HTTP(S) origin. Request redirects are disabled.
    pub fn new(endpoint: &str, token: &str) -> Result<Self, Error> {
        let origin = Url::parse(endpoint).map_err(|_| Error::Configuration)?;
        if !matches!(origin.scheme(), "http" | "https")
            || origin.host().is_none()
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.path() != "/"
            || origin.query().is_some()
            || origin.fragment().is_some()
            || token.is_empty()
            || token.bytes().any(|b| !b.is_ascii_graphic())
        {
            return Err(Error::Configuration);
        }
        let mut authorization =
            HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| Error::Configuration)?;
        authorization.set_sensitive(true);
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(45))
            .build()
            .map_err(transport)?;
        Ok(Self {
            http,
            origin,
            authorization,
        })
    }

    /// Reads IRONWEAVE_URL and one of IRONWEAVE_TOKEN or IRONWEAVE_TOKEN_FILE.
    pub fn from_env() -> Result<Self, Error> {
        let endpoint = match env::var("IRONWEAVE_URL") {
            Ok(url) => url,
            Err(env::VarError::NotPresent) => "http://127.0.0.1:8787".into(),
            Err(_) => return Err(Error::Configuration),
        };
        let token = match (
            env::var_os("IRONWEAVE_TOKEN"),
            env::var_os("IRONWEAVE_TOKEN_FILE"),
        ) {
            (Some(t), None) => t.into_string().map_err(|_| Error::Configuration)?,
            (None, Some(path)) => std::fs::read_to_string(path)
                .map_err(|_| Error::Configuration)?
                .trim_end_matches(['\r', '\n'])
                .to_owned(),
            _ => return Err(Error::Configuration),
        };
        Self::new(&endpoint, &token)
    }

    fn url(&self, path: &[&str]) -> Result<Url, Error> {
        if path.iter().any(|s| matches!(*s, "" | "." | "..")) {
            return Err(Error::InvalidRequest);
        }
        let mut url = self.origin.clone();
        url.path_segments_mut()
            .map_err(|_| Error::Configuration)?
            .pop_if_empty()
            .push("v1")
            .extend(path);
        Ok(url)
    }

    fn request(&self, method: Method, path: &[&str]) -> Result<RequestBuilder, Error> {
        Ok(self
            .http
            .request(method, self.url(path)?)
            .header(reqwest::header::AUTHORIZATION, self.authorization.clone()))
    }

    pub async fn create_thread(&self, name: Option<&str>) -> Result<Thread, Error> {
        send(
            self.request(Method::POST, &["threads"])?
                .json(&json!({"thread": name})),
        )
        .await
    }

    /// Retries must retain the thread, key, revision, and input.
    pub async fn submit(
        &self,
        thread: &str,
        key: &str,
        revision: u64,
        input: Value,
    ) -> Result<RunRecord, Error> {
        let key = HeaderValue::from_str(key).map_err(|_| Error::InvalidRequest)?;
        send(
            self.request(Method::POST, &["threads", thread, "runs"])?
                .header("Idempotency-Key", key)
                .json(&json!({"expected_revision":revision,"input":input})),
        )
        .await
    }

    /// Select an exact registered agent. The same request key binds the name, version and input.
    pub async fn submit_agent(
        &self,
        thread: &str,
        key: &str,
        revision: u64,
        name: &str,
        version: &str,
        input: Value,
    ) -> Result<RunRecord, Error> {
        let key = HeaderValue::from_str(key).map_err(|_| Error::InvalidRequest)?;
        send(self.request(Method::POST, &["threads",thread,"runs"])?.header("Idempotency-Key",key)
            .json(&json!({"agent":{"name":name,"version":version},"expected_revision":revision,"input":input}))).await
    }

    pub async fn status(&self, run: &str) -> Result<RunRecord, Error> {
        send(self.request(Method::GET, &["runs", run])?).await
    }

    pub async fn checkpoint(&self, run: &str, revision: u64) -> Result<Value, Error> {
        send(
            self.request(Method::GET, &["runs", run, "checkpoint"])?
                .query(&[("revision", revision)]),
        )
        .await
    }

    pub async fn cancel(&self, run: &str, revision: u64) -> Result<RunRecord, Error> {
        send(
            self.request(Method::POST, &["runs", run, "cancel"])?
                .json(&json!({"expected_revision":revision})),
        )
        .await
    }

    pub async fn decide(
        &self,
        run: &str,
        interrupt: &str,
        revision: u64,
        decision: Decision,
    ) -> Result<RunRecord, Error> {
        send(
            self.request(
                Method::POST,
                &["runs", run, "interrupts", interrupt, "response"],
            )?
            .json(&json!({"expected_revision":revision,"decision":decision})),
        )
        .await
    }
}

fn check(response: Response) -> Result<Response, Error> {
    match response.status().as_u16() {
        200..=299 => Ok(response),
        400 | 422 => Err(Error::InvalidRequest),
        401 | 403 => Err(Error::Unauthorized),
        404 => Err(Error::NotFound),
        409 => Err(Error::Conflict),
        status => Err(Error::Http(status)),
    }
}

async fn send<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, Error> {
    let response = request
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(transport)?;
    check(response)?.json().await.map_err(|e| {
        if e.is_decode() {
            Error::Protocol
        } else {
            transport(e)
        }
    })
}
