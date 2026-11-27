//! Optional MCP client for host-configured stdio and Streamable HTTP endpoints.
//! Fixture coverage includes protocol revision 2025-06-18, tool discovery and calls,
//! and one flat form elicitation per tool call. Streamable HTTP uses POST with JSON
//! responses and a response-scoped SSE stream. See `tests/mcp_flow.rs`.
//!
//! Discover the endpoint, then register selected tools on the agent's registry with
//! an [`Elicitations`] bound to the run's initialized checkpoint. Each invocation
//! opens its own session and checks the peer's advertised identity and capabilities.
//! The original graph tool node waits while the host reviews the live form.
//! After an agent or process is cancelled, dispose of the run through the checkpoint
//! store's cancellation path. A form reply requires the original live session.
mod call;
mod elicitation;
mod transport;
pub use elicitation::{Elicitations, Form, FormDecision};
use ironweave_core::{SchemaValidator, ToolDefinition, ToolError};
use rmcp::model::ProtocolVersion;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use tokio::time::timeout;
pub use transport::Endpoint;
use transport::{Handler, SETUP_TIMEOUT, Session};

#[derive(Debug, thiserror::Error)]
pub enum McpError {
    #[error("MCP transport failed: {0}")]
    Transport(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("MCP form response channel closed")]
    Closed,
    #[error("server reported a tool execution failure for {0}")]
    Execution(String),
    #[error(transparent)]
    Checkpoint(#[from] ironweave_runtime::RecoveryError),
    #[error("MCP request timed out")]
    Timeout,
    #[error("unsupported server negotiation: {0}")]
    Negotiation(String),
    #[error("invalid tool or elicitation schema: {0}")]
    Schema(String),
    #[error(transparent)]
    Tool(#[from] ToolError),
}
impl McpError {
    fn transport(e: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Transport(Box::new(e))
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Server {
    pub name: String,
    pub version: String,
    pub protocol: String,
    pub capabilities: Value,
}
impl Server {
    fn negotiated(session: &Session) -> Result<Self, McpError> {
        let info = session
            .peer_info()
            .ok_or_else(|| McpError::Negotiation("no peer identity".into()))?;
        if info.protocol_version != ProtocolVersion::V_2025_06_18
            || info.capabilities.tools.is_none()
        {
            return Err(McpError::Negotiation(format!(
                "{} with capabilities {}",
                info.protocol_version,
                json!(info.capabilities)
            )));
        }
        Ok(Server {
            name: info.server_info.name.clone(),
            version: info.server_info.version.clone(),
            protocol: info.protocol_version.to_string(),
            capabilities: json!(info.capabilities),
        })
    }
}

pub struct McpClient {
    endpoint: Endpoint,
    server: Server,
    tools: Vec<ToolDefinition>,
    outputs: BTreeMap<String, Arc<SchemaValidator>>,
}
impl std::fmt::Debug for McpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpClient")
            .field("server", &self.server)
            .field("tools", &self.tools)
            .finish_non_exhaustive()
    }
}
impl McpClient {
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }
    pub fn server(&self) -> &Server {
        &self.server
    }
    pub fn tools(&self) -> &[ToolDefinition] {
        &self.tools
    }
    pub async fn discover(endpoint: Endpoint) -> Result<Self, McpError> {
        let session = endpoint.connect(Handler(None)).await?;
        let discovery = async {
            let server = Server::negotiated(&session)?;
            let tools = session
                .list_all_tools()
                .await
                .map_err(McpError::transport)?;
            let mut outputs = BTreeMap::new();
            let mut names = BTreeSet::new();
            let tools = tools
                .into_iter()
                .map(|tool| {
                    let name = tool.name.into_owned();
                    if !names.insert(name.clone()) {
                        return Err(ToolError::Duplicate(name).into());
                    }
                    let parameters = Value::Object((*tool.input_schema).clone());
                    if parameters["type"] != "object" {
                        return Err(McpError::Schema(format!(
                            "{name}: expected object inputSchema"
                        )));
                    }
                    SchemaValidator::new(&parameters)
                        .map_err(|e| McpError::Schema(e.to_string()))?;
                    if let Some(output) = tool.output_schema {
                        let schema = Value::Object((*output).clone());
                        if schema["type"] != "object" {
                            return Err(McpError::Schema(format!(
                                "{name}: expected object outputSchema"
                            )));
                        }
                        let validator = SchemaValidator::new(&schema)
                            .map_err(|e| McpError::Schema(e.to_string()))?;
                        outputs.insert(name.clone(), Arc::new(validator));
                    }
                    Ok(ToolDefinition {
                        name,
                        description: tool.description.unwrap_or_default().into_owned(),
                        parameters,
                        strict: false,
                    })
                })
                .collect::<Result<_, McpError>>()?;
            Ok(Self {
                endpoint,
                server,
                tools,
                outputs,
            })
        };
        let result = timeout(SETUP_TIMEOUT, discovery).await;
        session.cancel().await.map_err(McpError::transport)?;
        result.map_err(|_| McpError::Timeout)?
    }
}
