use crate::{
    Elicitations, Endpoint, McpClient, McpError, Server,
    transport::{CALL_TIMEOUT, Handler},
};
use ironweave_core::{SchemaValidator, ToolError, ToolOutput, ToolRegistry};
use ironweave_runtime::{CheckpointStore, ProposedCall};
use rmcp::model::CallToolRequestParam;
use std::sync::Arc;
use tokio::{sync::mpsc, time::timeout};

struct Binding<S> {
    endpoint: Endpoint,
    server: Server,
    host: Arc<Elicitations<S>>,
    output: Option<Arc<SchemaValidator>>,
}

impl McpClient {
    /// Expose a single discovered tool to this run. The registry applies the host's
    /// permission grants and the advertised input schema before opening a call session.
    pub fn register<S: CheckpointStore + 'static>(
        &self,
        name: &str,
        registry: &mut ToolRegistry,
        host: Arc<Elicitations<S>>,
    ) -> Result<(), McpError> {
        let definition = self
            .tools
            .iter()
            .find(|d| d.name == name)
            .ok_or_else(|| ToolError::Unknown(name.into()))?
            .clone();
        let tool = definition.name.clone();
        let route = Arc::new(Binding {
            endpoint: self.endpoint.clone(),
            server: self.server.clone(),
            host,
            output: self.outputs.get(name).cloned(),
        });
        registry.register_dynamic(definition, move |id, arguments, _context| {
            let route = route.clone();
            let call = ProposedCall {
                id,
                tool: tool.clone(),
                arguments,
                provider_call_id: None,
                resource_version: Some(0),
            };
            async move {
                route
                    .invoke(call)
                    .await
                    .map_err(|e| ToolError::Handler(e.to_string()))
            }
        })?;
        Ok(())
    }
}
impl<S: CheckpointStore> Binding<S> {
    async fn invoke(&self, call: ProposedCall) -> Result<ToolOutput, McpError> {
        self.host.active(&call).await?;
        let (tx, mut forms) = mpsc::channel(1);
        let session = self.endpoint.connect(Handler(Some(tx))).await?;
        let mut review = None;
        let execute = async {
            if Server::negotiated(&session)? != self.server {
                return Err(McpError::Negotiation(
                    "server identity or capabilities changed after discovery".into(),
                ));
            }
            let arguments = call
                .arguments
                .as_object()
                .ok_or_else(|| ToolError::Arguments(call.tool.clone()))?;
            let tool = session.call_tool(CallToolRequestParam {
                name: call.tool.clone().into(),
                arguments: Some(arguments.clone()),
            });
            tokio::pin!(tool);
            loop {
                tokio::select! {
                    result = &mut tool => {
                        return self.output(&call, result.map_err(McpError::transport)?);
                    }
                    request = forms.recv() => {
                        let form = request.ok_or(McpError::Closed)?;
                        review = Some(self.host.present(&self.server, &call, form).await?);
                    }
                }
            }
        };
        let result = timeout(CALL_TIMEOUT, execute).await;
        let closed = session.cancel().await;
        if let Some(review) = review {
            if self.host.retire(&review).await? {
                return Err(McpError::Closed);
            }
        }
        closed.map_err(McpError::transport)?;
        result.map_err(|_| McpError::Timeout)?
    }

    fn output(
        &self,
        call: &ProposedCall,
        result: rmcp::model::CallToolResult,
    ) -> Result<ToolOutput, McpError> {
        if result.is_error == Some(true) {
            return Err(McpError::Execution(call.id.clone()));
        }
        if let Some(validator) = &self.output {
            let content = result
                .structured_content
                .as_ref()
                .ok_or_else(|| McpError::Schema("missing structured content".into()))?;
            validator
                .validate(content)
                .map_err(|e| McpError::Schema(format!("invalid structured content: {e}")))?;
        }
        Ok(ToolOutput::new(
            serde_json::to_string(&result).map_err(McpError::transport)?,
        ))
    }
}
