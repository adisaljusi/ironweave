use ironweave::{
    ContentKind, Message, ModelCapabilities, ModelId, ModelRequest, ToolContext,
    agent::{AgentConfig, RunIdentity},
};
use ironweave_mcp::Endpoint;
use ironweave_openai::{OpenAiResponses, ResponsesConfig};
use ironweave_testkit::http::Loopback;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    task::JoinHandle,
};
pub struct Peer {
    pub endpoint: Endpoint,
    child: Option<Child>,
    log: tempfile::NamedTempFile,
}
impl Peer {
    pub async fn start(http: bool, mode: &str) -> Self {
        let log = tempfile::NamedTempFile::new().unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mcp/server.py");
        let args: Vec<PathBuf> = vec![
            script,
            "--mode".into(),
            mode.into(),
            "--log".into(),
            log.path().into(),
        ];
        let (endpoint, child) = if http {
            let mut child = Command::new("python3")
                .args(&args)
                .arg("--http")
                .kill_on_drop(true)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let address = BufReader::new(child.stdout.take().unwrap())
                .lines()
                .next_line()
                .await
                .unwrap()
                .unwrap();
            (Endpoint::StreamableHttp(address), Some(child))
        } else {
            (Endpoint::stdio("python3", args), None)
        };
        Self {
            endpoint,
            child,
            log,
        }
    }
    pub fn events(&self) -> Vec<Value> {
        std::fs::read_to_string(self.log.path())
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect()
    }
    pub async fn close(mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            assert!(child.wait().await.unwrap().success());
        }
    }
}
pub fn request() -> ModelRequest {
    ModelRequest {
        model: ModelId::from_config(Some("orders")).unwrap(),
        messages: vec![Message::user("where is order 42?")],
        options: Default::default(),
    }
}
pub fn config() -> AgentConfig {
    AgentConfig::new(
        RunIdentity {
            thread: "orders".into(),
            run: "run-5".into(),
            parent: None,
        },
        ToolContext::new("clerk", ["lookup", "local"]),
    )
}
pub fn call() -> Value {
    json!({"type":"function_call","name":"lookup","call_id":"order-call-97","arguments":"{\"order\":42}"})
}
pub async fn model(outputs: Vec<Value>) -> (OpenAiResponses, JoinHandle<Vec<Value>>) {
    let peer = Loopback::bind().await.unwrap();
    let uri = format!("http://{}/responses", peer.address().unwrap());
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for item in outputs {
            let mut exchange = peer.receive().await.unwrap();
            requests.push(serde_json::from_slice(&exchange.body).unwrap());
            let body = json!({"id":"resp","model":"orders","status":"completed","output":[item]});
            exchange.start(200, "application/json").await.unwrap();
            exchange.write(body.to_string().as_bytes()).await.unwrap();
        }
        requests
    });
    (
        OpenAiResponses::new(
            reqwest::Client::new(),
            ResponsesConfig {
                endpoint: &uri,
                api_key: "offline",
                model: request().model,
                capabilities: ModelCapabilities {
                    streaming: false,
                    tool_calling: true,
                    structured_output: false,
                    input_kinds: vec![
                        ContentKind::Text,
                        ContentKind::ToolCall,
                        ContentKind::ToolResult,
                        ContentKind::HostedTool,
                    ],
                },
            },
        )
        .unwrap(),
        handle,
    )
}
