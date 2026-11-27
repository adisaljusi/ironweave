use ironweave::{ContentKind, Message, ModelCapabilities, ModelId, ModelRequest};
use ironweave_openai::{OpenAiResponses, ResponsesConfig};
use ironweave_testkit::http::Loopback;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

pub struct Provider {
    endpoint: String,
    calls: Arc<AtomicUsize>,
    server: tokio::task::JoinHandle<()>,
}

impl Provider {
    pub async fn start(reply: impl Fn(usize, Value) -> (u16, String) + Send + 'static) -> Self {
        let server = Loopback::bind().await.unwrap();
        let endpoint = format!("http://{}/v1/responses", server.address().unwrap());
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let server = tokio::spawn(async move {
            loop {
                let mut exchange = server.receive().await.unwrap();
                let body: Value = serde_json::from_slice(&exchange.body).unwrap();
                let stream = body["stream"] == true;
                let id = counter.fetch_add(1, Ordering::Relaxed) + 1;
                let (status, text) = reply(id, body);
                let content_type = if stream {
                    "text/event-stream"
                } else {
                    "application/json"
                };
                exchange.start(status, content_type).await.unwrap();
                exchange.write(text.as_bytes()).await.unwrap();
            }
        });
        Self {
            endpoint,
            calls,
            server,
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }

    pub fn model(&self, id: &str) -> OpenAiResponses {
        OpenAiResponses::new(
            reqwest::Client::new(),
            ResponsesConfig {
                endpoint: &self.endpoint,
                model: ModelId::from_config(Some(id)).unwrap(),
                api_key: "fixture",
                capabilities: ModelCapabilities {
                    streaming: true,
                    tool_calling: true,
                    structured_output: true,
                    input_kinds: vec![
                        ContentKind::Text,
                        ContentKind::Image,
                        ContentKind::ToolCall,
                        ContentKind::ToolResult,
                    ],
                },
            },
        )
        .unwrap()
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.server.abort();
    }
}

pub fn request() -> ModelRequest {
    ModelRequest {
        model: ModelId::from_config(Some("fixture-model")).unwrap(),
        messages: vec![Message::user("Which order?")],
        options: Default::default(),
    }
}

pub fn answer(id: usize, body: Value) -> (u16, String) {
    let response = json!({
        "model":body["model"],"status":"completed","id":format!("response-{id}"),
        "output":[{"id":"message-1","type":"message","content":[{"type":"output_text","text":"{\"order\":\"A-104\"}"}]}],
        "usage":{"input_tokens":17,"output_tokens":8}
    });
    if body["stream"] == true {
        let completed = json!({"type":"response.completed","response":response});
        (200, format!("{DELTA}data: {completed}\n\n"))
    } else {
        (200, response.to_string())
    }
}

pub const DELTA: &str = "data: {\"type\":\"response.output_text.delta\",\"item_id\":\"message-1\",\"output_index\":0,\"content_index\":0,\"delta\":\"{\"}\n\n";

/// One deployment with two configured model IDs at the same HTTP endpoint.
pub struct Models(pub OpenAiResponses, pub OpenAiResponses);
impl Models {
    fn select(&self, id: &ModelId) -> &OpenAiResponses {
        if id.as_str() == "fixture-model" {
            &self.0
        } else {
            &self.1
        }
    }
}
impl ironweave::ModelAdapter for Models {
    fn capabilities(&self, id: &ModelId) -> Result<&ModelCapabilities, ironweave::ModelError> {
        self.select(id).capabilities(id)
    }
    fn generate<'a>(&'a self, req: &'a ModelRequest) -> ironweave::ModelFuture<'a> {
        self.select(&req.model).generate(req)
    }
    fn stream<'a>(
        &'a self,
        req: &'a ModelRequest,
    ) -> Result<ironweave::ModelStream<'a>, ironweave::ModelError> {
        self.select(&req.model).stream(req)
    }
}
