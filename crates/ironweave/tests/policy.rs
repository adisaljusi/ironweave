#![cfg(feature = "agent")]
use futures_util::future::BoxFuture;
use ironweave::{agent::*, decisions::*, middleware::*, *};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

struct Fixed(Value);
impl DecisionModel for Fixed {
    fn predict<'a>(&'a self, _: DecisionInput<'a>) -> BoxFuture<'a, Result<Value, ModelError>> {
        Box::pin(async { Ok(self.0.clone()) })
    }
}

fn id(name: &str) -> ModelId {
    ModelId::from_config(Some(name)).unwrap()
}
fn request(name: &str) -> ModelRequest {
    ModelRequest {
        model: id(name),
        options: Default::default(),
        messages: vec![Message::user("where?")],
    }
}
fn config() -> AgentConfig {
    AgentConfig::new(
        RunIdentity {
            thread: "orders".into(),
            run: "r".into(),
            parent: None,
        },
        ToolContext::new("user", ["lookup"]),
    )
}
#[tokio::test]
async fn route_by_decision() {
    context::run().await;
    let req = request("B");
    let reply = ModelResponse {
        model: req.model.clone(),
        content: vec![ContentBlock::text("routed")],
        usage: None,
        provider_metadata: Default::default(),
    };
    let provider = Arc::new(ironweave_testkit::ScriptedModel::new(
        ModelCapabilities::text_only(),
        req,
        reply,
    ));
    let router = RouteModel::new(
        Arc::new(Fixed(json!("orders"))),
        "choose a department",
        BTreeMap::from([(
            "orders".into(),
            (id("B"), provider.clone() as Arc<dyn ModelAdapter>),
        )]),
    );
    let outcome = Agent::new(provider.clone(), ToolRegistry::default())
        .with_middleware(Arc::new(router))
        .invoke(request("A"), config())
        .await
        .unwrap();
    assert_eq!(
        outcome.messages.last().unwrap().content,
        [ContentBlock::text("routed")]
    );
    assert_eq!(outcome.model_calls, 2);
    assert_eq!(provider.invocations(), 1);
    println!("classifier selected B, observed one classifier and one B generation");
    for (domain, value, expected) in [
        (AnswerType::Binary, json!(false), Decision::Binary(false)),
        (
            AnswerType::Ordinal { min: 1, max: 5 },
            json!(5),
            Decision::Ordinal(5),
        ),
        (
            AnswerType::BoundingBox,
            json!([0.0, 0.25, 1.0, 0.5]),
            Decision::BoundingBox([0.0, 0.25, 1.0, 0.5]),
        ),
    ] {
        let input = DecisionInput {
            question: "classify",
            answer_type: &domain,
            messages: &[],
        };
        assert_eq!(decide(&Fixed(value), input).await.unwrap(), expected);
    }
}

#[derive(Default)]
struct Revoke;
impl Middleware for Revoke {
    fn wrap_tool<'a>(
        &'a self,
        ctx: &'a PolicyContext,
        _: &'a ToolCall<'a>,
        next: ToolNext<'a>,
    ) -> PolicyFuture<'a, ToolOutput> {
        ctx.retain_tools(|_| false);
        next.run()
    }
}

#[tokio::test]
async fn blocked_dispatch() {
    retries::run().await;
    use std::sync::atomic::{AtomicUsize, Ordering};
    for case in ["classification", "revocation", "cached", "tool budget"] {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut tools = ToolRegistry::default();
        tools
            .register("lookup", "Find order", {
                let calls = calls.clone();
                move |_: String, _| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    async { Ok(ToolOutput::new("found")) }
                }
            })
            .unwrap();
        let mut req = request("A");
        req.options.tools = tools.definitions(&config().context);
        let reply = ModelResponse {
            model: id("A"),
            content: vec![ContentBlock::ToolCall {
                call_id: "c".into(),
                name: "lookup".into(),
                arguments: json!("synthetic"),
            }],
            usage: None,
            provider_metadata: Default::default(),
        };
        let provider = Arc::new(ironweave_testkit::ScriptedModel::new(
            ModelCapabilities {
                tool_calling: true,
                ..ModelCapabilities::text_only()
            },
            req,
            reply,
        ));
        let layer: Arc<dyn Middleware> = match case {
            "revocation" => Arc::new(Revoke),
            "cached" => Arc::new(CachedCall),
            _ => Arc::new(GuardTool::new(
                "lookup",
                "Allow this lookup?",
                Arc::new(Fixed(json!(case == "tool budget"))),
            )),
        };
        let mut cfg = config();
        if case == "tool budget" {
            cfg.tool_call_budget = 0;
        }
        let err = Agent::new(provider.clone(), tools)
            .with_middleware(layer)
            .invoke(request("A"), cfg)
            .await
            .unwrap_err();
        if case == "tool budget" {
            assert!(matches!(err, AgentError::ToolCallBudget), "{err}");
        } else {
            assert!(
                matches!(err,AgentError::Tool(ToolError::Denied(ref name)) if name=="lookup"),
                "{err}"
            );
        }
        assert_eq!(provider.invocations(), usize::from(case != "cached"));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        println!("{case}: {err}, handler count=0");
    }
    for (domain, answer) in [
        (AnswerType::Binary, json!("yes")),
        (
            AnswerType::Category(["known".to_string()].into()),
            json!("unknown"),
        ),
        (AnswerType::Ordinal { min: 1, max: 5 }, json!(6)),
        (AnswerType::Ordinal { min: 1, max: 5 }, json!(1.5)),
        (AnswerType::BoundingBox, json!([0.1, 0.1, 1.1, 0.9])),
        (AnswerType::BoundingBox, json!([0.8, 0.1, 0.2, 0.9])),
    ] {
        let err = decide(
            &Fixed(answer.clone()),
            DecisionInput {
                question: "classify",
                answer_type: &domain,
                messages: &[],
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DecisionError::Answer), "{domain:?}, {answer}");
        println!("rejected {domain:?} answer {answer}");
    }
}

#[path = "policy/retries.rs"]
mod retries;

#[path = "policy/context.rs"]
mod context;

struct CachedCall;
impl Middleware for CachedCall {
    fn before_model<'a>(
        &'a self,
        _: &'a PolicyContext,
        call: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        call.request.options.tools.clear();
        Box::pin(async { Ok(()) })
    }
    fn wrap_model<'a>(
        &'a self,
        _: &'a PolicyContext,
        call: ModelCall,
        _: ModelNext<'a>,
    ) -> PolicyFuture<'a, ModelResponse> {
        Box::pin(async move {
            Ok(ModelResponse {
                model: call.request.model,
                content: vec![ContentBlock::ToolCall {
                    call_id: "cached".into(),
                    name: "lookup".into(),
                    arguments: json!("synthetic"),
                }],
                usage: None,
                provider_metadata: Default::default(),
            })
        })
    }
}

#[tokio::test]
async fn dropped_handle_finishes_middleware() {
    struct Wait {
        entered: tokio::sync::Notify,
        finished: std::sync::Mutex<Vec<RunStatus>>,
    }
    impl Middleware for Wait {
        fn before_model<'a>(
            &'a self,
            _: &'a PolicyContext,
            _: &'a mut ModelCall,
        ) -> PolicyFuture<'a, ()> {
            Box::pin(async move {
                self.entered.notify_one();
                std::future::pending().await
            })
        }
        fn after_run(&self, _: &PolicyContext, status: &RunStatus) {
            self.finished.lock().unwrap().push(status.clone());
        }
    }

    let wait = Arc::new(Wait {
        entered: tokio::sync::Notify::new(),
        finished: Default::default(),
    });
    let provider = Arc::new(ironweave_testkit::ScriptedModel::new(
        ModelCapabilities::text_only(),
        request("A"),
        ModelResponse {
            model: id("A"),
            content: vec![ContentBlock::text("unreachable")],
            usage: None,
            provider_metadata: Default::default(),
        },
    ));
    let agent = Agent::new(provider.clone(), ToolRegistry::default()).with_middleware(wait.clone());
    let (run, mut observer) = agent.stream(request("A"), config()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        wait.entered.notified().await;
        drop(run);
        let event = observer.recv().await.unwrap().unwrap();
        let status = RunStatus::Failed(ironweave_runtime::RunError::Cancelled);
        assert_eq!(event.kind, EventKind::Terminal(status.clone()));
        assert_eq!(*wait.finished.lock().unwrap(), [status]);
    })
    .await
    .unwrap();
    assert_eq!(provider.invocations(), 0);
}

#[path = "policy/parent.rs"]
mod parent;

#[tokio::test]
async fn resumed_middleware_uses_checkpoint_parent() {
    parent::run().await;
}

#[path = "policy/siblings.rs"]
mod siblings;

#[tokio::test]
async fn receipt_preserves_revoked_sibling_grant() {
    siblings::run().await;
}
