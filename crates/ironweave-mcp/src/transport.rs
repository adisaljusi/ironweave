//! The configured endpoint is owned by the host. Each tool invocation opens a
//! dedicated session so a server-initiated request can belong to only one call.
use crate::McpError;
use rmcp::{
    ClientHandler, RoleClient, ServiceExt,
    model::{
        ClientCapabilities, ClientInfo, CreateElicitationRequestParam, CreateElicitationResult,
        ElicitationCapability, ErrorData, ProtocolVersion,
    },
    service::{RequestContext, RunningService},
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use std::{ffi::OsString, time::Duration};
use tokio::{
    process::Command,
    sync::{mpsc, oneshot},
    time::timeout,
};

pub(crate) const SETUP_TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(300);
pub(crate) const VERSION: &str = "2025-06-18";

#[derive(Debug, Clone)]
pub enum Endpoint {
    Stdio {
        program: OsString,
        args: Vec<OsString>,
    },
    StreamableHttp(String),
}
impl Endpoint {
    pub fn stdio(
        program: impl Into<OsString>,
        args: impl IntoIterator<Item = impl Into<OsString>>,
    ) -> Self {
        Self::Stdio {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
        }
    }
    pub(crate) async fn connect(&self, handler: Handler) -> Result<Session, McpError> {
        let open = async {
            match self {
                Self::Stdio { program, args } => {
                    let mut cmd = Command::new(program);
                    cmd.args(args).kill_on_drop(true);
                    let transport = TokioChildProcess::new(cmd).map_err(McpError::transport)?;
                    handler.serve(transport).await.map_err(McpError::transport)
                }
                Self::StreamableHttp(uri) => {
                    let mut headers = reqwest::header::HeaderMap::new();
                    headers.insert(
                        "mcp-protocol-version",
                        reqwest::header::HeaderValue::from_static(VERSION),
                    );
                    let client = reqwest::Client::builder()
                        .default_headers(headers)
                        .redirect(reqwest::redirect::Policy::none())
                        .connect_timeout(SETUP_TIMEOUT)
                        .timeout(CALL_TIMEOUT)
                        .build()
                        .map_err(McpError::transport)?;
                    let transport = StreamableHttpClientTransport::with_client(
                        client,
                        StreamableHttpClientTransportConfig::with_uri(uri.clone()),
                    );
                    handler.serve(transport).await.map_err(McpError::transport)
                }
            }
        };
        timeout(SETUP_TIMEOUT, open)
            .await
            .map_err(|_| McpError::Timeout)?
    }
}

pub(crate) type Session = RunningService<RoleClient, Handler>;
pub(crate) struct Request {
    pub id: String,
    pub form: CreateElicitationRequestParam,
    pub reply: oneshot::Sender<Result<CreateElicitationResult, ErrorData>>,
}
pub(crate) struct Handler(pub Option<mpsc::Sender<Request>>);
impl ClientHandler for Handler {
    fn get_info(&self) -> ClientInfo {
        let mut info = ClientInfo {
            protocol_version: ProtocolVersion::V_2025_06_18,
            capabilities: ClientCapabilities {
                elicitation: self.0.as_ref().map(|_| ElicitationCapability::default()),
                ..Default::default()
            },
            ..Default::default()
        };
        info.client_info.name = "ironweave-mcp".into();
        info.client_info.version = env!("CARGO_PKG_VERSION").into();
        info
    }
    async fn create_elicitation(
        &self,
        form: CreateElicitationRequestParam,
        context: RequestContext<RoleClient>,
    ) -> Result<CreateElicitationResult, ErrorData> {
        let closed =
            || ErrorData::invalid_request("no pending tool call accepts this request", None);
        let (reply, answer) = oneshot::channel();
        self.0
            .as_ref()
            .ok_or_else(closed)?
            .try_send(Request {
                id: context.id.to_string(),
                form,
                reply,
            })
            .map_err(|_| closed())?;
        tokio::select! {
            answer = answer => answer.map_err(|_| closed())?,
            () = context.ct.cancelled() => Err(closed()),
        }
    }
}
