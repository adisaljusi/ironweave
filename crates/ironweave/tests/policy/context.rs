use super::*;
use std::sync::Mutex;

struct Audit(&'static str, Arc<Mutex<Vec<String>>>);
impl Audit {
    fn note(&self, event: &str) {
        self.1.lock().unwrap().push(format!("{}.{event}", self.0));
    }
}
impl Middleware for Audit {
    fn before_run<'a>(
        &'a self,
        _: &'a PolicyContext,
        _: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        self.note("run.enter");
        Box::pin(async { Ok(()) })
    }
    fn after_run(&self, _: &PolicyContext, status: &RunStatus) {
        self.note(match status {
            RunStatus::Succeeded => "run.ok",
            _ => "run.failed",
        });
    }
    fn before_model<'a>(
        &'a self,
        _: &'a PolicyContext,
        _: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        self.note("step.enter");
        Box::pin(async { Ok(()) })
    }
    fn after_model(&self, _: &PolicyContext, _: &mut Result<ModelResponse, AgentError>) {
        self.note("step.exit");
    }
    fn wrap_model<'a>(
        &'a self,
        _: &'a PolicyContext,
        call: ModelCall,
        next: ModelNext<'a>,
    ) -> PolicyFuture<'a, ModelResponse> {
        Box::pin(async move {
            self.note("model.enter");
            let res = next.run(call).await;
            self.note("model.exit");
            res
        })
    }
    fn wrap_tool<'a>(
        &'a self,
        _: &'a PolicyContext,
        _: &'a ToolCall<'a>,
        next: ToolNext<'a>,
    ) -> PolicyFuture<'a, ToolOutput> {
        Box::pin(async move {
            self.note("tool.enter");
            let res = next.run().await;
            self.note("tool.exit");
            res
        })
    }
}
struct Reader {
    caps: ModelCapabilities,
    requests: Mutex<Vec<ModelRequest>>,
}
impl ModelAdapter for Reader {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.caps)
    }
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        self.requests.lock().unwrap().push(request.clone());
        Box::pin(async move {
            let content = if request.messages.last().unwrap().role == Role::Tool {
                ContentBlock::text("delivered")
            } else {
                ContentBlock::ToolCall {
                    call_id: "k".into(),
                    name: "lookup".into(),
                    arguments: json!("order-42"),
                }
            };
            Ok(ModelResponse {
                model: request.model.clone(),
                content: vec![content],
                usage: None,
                provider_metadata: Default::default(),
            })
        })
    }
}
struct Summary {
    caps: ModelCapabilities,
    requests: Mutex<Vec<ModelRequest>>,
}
impl ModelAdapter for Summary {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.caps)
    }
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        self.requests.lock().unwrap().push(request.clone());
        Box::pin(async move {
            Ok(ModelResponse {
                model: request.model.clone(),
                content: vec![ContentBlock::text("previous order")],
                usage: None,
                provider_metadata: Default::default(),
            })
        })
    }
}
struct ReadOnly;
impl Middleware for ReadOnly {
    fn before_run<'a>(
        &'a self,
        ctx: &'a PolicyContext,
        _: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        ctx.retain_tools(|n| n == "lookup");
        Box::pin(async { Ok(()) })
    }
}

pub(super) async fn run() {
    let reader = Arc::new(Reader {
        caps: ModelCapabilities {
            tool_calling: true,
            input_kinds: vec![
                ContentKind::Text,
                ContentKind::ToolCall,
                ContentKind::ToolResult,
            ],
            ..ModelCapabilities::text_only()
        },
        requests: Mutex::default(),
    });
    let mut tools = ToolRegistry::default();
    for name in ["lookup", "edit"] {
        tools
            .register(name, "order", |_: String, _| async {
                Ok(ToolOutput::new("shipped"))
            })
            .unwrap();
    }
    let audit = Arc::new(Mutex::new(vec![]));
    let agent = Agent::new(reader.clone(), tools)
        .with_middleware(Arc::new(Audit("a", audit.clone())))
        .with_middleware(Arc::new(Audit("b", audit.clone())));
    let mut req = request("A");
    req.messages = vec![
        Message::user("old ref=abc"),
        Message::user("current ref=abc"),
    ];
    let summarizer = Arc::new(Summary {
        caps: ModelCapabilities::text_only(),
        requests: Mutex::default(),
    });
    let config_for = |run: &str| {
        let mut cfg = config();
        cfg.identity.run = run.into();
        cfg.context = ToolContext::new("user", ["lookup", "edit"]);
        cfg
    };
    let mut restricted = config_for("restricted");
    restricted.model_call_budget = 3;
    restricted.tool_call_budget = 1;
    restricted.middleware = vec![
        Arc::new(ReadOnly),
        Arc::new(RedactText::new("abc", "***").unwrap()),
        Arc::new(SummarizeHistory::new(1, id("summary"), summarizer.clone())),
    ];
    let out = agent.invoke(req, restricted).await.unwrap();
    assert_eq!(out.model_calls, 3);
    assert_eq!(
        out.messages.last().unwrap().content,
        [ContentBlock::text("delivered")]
    );
    {
        let calls = summarizer.requests.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].model, id("summary"));
        assert_eq!(calls[0].messages[0].role, Role::System);
        assert_eq!(calls[0].messages[1..], [Message::user("old ref=***")]);
    }
    let expected = [
        "a.run.enter",
        "b.run.enter",
        "a.step.enter",
        "b.step.enter",
        "a.model.enter",
        "b.model.enter",
        "b.model.exit",
        "a.model.exit",
        "b.step.exit",
        "a.step.exit",
        "a.tool.enter",
        "b.tool.enter",
        "b.tool.exit",
        "a.tool.exit",
        "a.step.enter",
        "b.step.enter",
        "a.model.enter",
        "b.model.enter",
        "b.model.exit",
        "a.model.exit",
        "b.step.exit",
        "a.step.exit",
        "b.run.ok",
        "a.run.ok",
    ];
    assert_eq!(*audit.lock().unwrap(), expected);
    let next = agent
        .invoke(request("A"), config_for("unrestricted"))
        .await
        .unwrap();
    assert_eq!(next.model_calls, 2);
    let requests = reader.requests.lock().unwrap();
    assert_eq!(
        requests[0].messages[0].content,
        [ContentBlock::text("previous order")]
    );
    assert_eq!(
        requests[0].messages[1].content,
        [ContentBlock::text("current ref=***")]
    );
    let names = |r: &ModelRequest| {
        r.options
            .tools
            .iter()
            .map(|t| t.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&requests[0]), ["lookup"]);
    assert_eq!(names(&requests[2]), ["edit", "lookup"]);
    println!(
        "one summary of redacted old context, two agent calls, one lookup; fresh run restored edit and lookup; hook order {expected:?}"
    );
}
