use ironweave::{agent::*, *};
use ironweave_observe::*;
use serde_json::json;
use std::{num::NonZeroUsize, sync::Arc, time::Duration};

fn limit(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}
const SECRET: &str = "private-token-fixture-14923";

struct Lookup {
    caps: ModelCapabilities,
    usage: Option<Usage>,
}
impl ModelAdapter for Lookup {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.caps)
    }
    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            tokio::time::advance(Duration::from_millis(5)).await;
            Ok(ModelResponse {
                model: request.model.clone(),
                content: if request
                    .messages
                    .last()
                    .is_some_and(|m| m.role == Role::Tool)
                {
                    vec![ContentBlock::text("done")]
                } else {
                    vec![ContentBlock::ToolCall {
                        call_id: "call-23".into(),
                        name: "lookup".into(),
                        arguments: json!(SECRET),
                    }]
                },
                usage: self.usage,
                provider_metadata: Default::default(),
            })
        })
    }
}
fn agent(usage: Option<Usage>, fail: bool) -> Agent {
    let mut tools = ToolRegistry::default();
    tools
        .register(
            "lookup",
            "Find an order",
            move |_: String, ctx| async move {
                ctx.progress(json!({"token":SECRET}));
                tokio::time::advance(Duration::from_millis(9)).await;
                if fail {
                    Err(ToolError::Handler(SECRET.into()))
                } else {
                    Ok(ToolOutput::new(SECRET))
                }
            },
        )
        .unwrap();
    Agent::new(
        Arc::new(Lookup {
            caps: ModelCapabilities {
                input_kinds: vec![
                    ContentKind::Text,
                    ContentKind::ToolCall,
                    ContentKind::ToolResult,
                ],
                tool_calling: true,
                ..ModelCapabilities::text_only()
            },
            usage,
        }),
        tools,
    )
}
fn config() -> AgentConfig {
    AgentConfig::new(
        RunIdentity {
            thread: "orders".into(),
            run: "child".into(),
            parent: Some("parent".into()),
        },
        ToolContext::new("operator", ["lookup"]),
    )
}
fn request(model: &str) -> ModelRequest {
    ModelRequest {
        model: ModelId::from_config(Some(model)).unwrap(),
        messages: vec![Message::user(SECRET)],
        options: Default::default(),
    }
}
fn prices() -> Vec<ModelPrice> {
    serde_json::from_str(include_str!("../../../fixtures/telemetry/prices.json")).unwrap()
}
async fn observed(
    model: &str,
    usage: Option<Usage>,
    fail: bool,
    collector: &mut Collector,
) -> Result<AgentOutcome, AgentError> {
    let (sink, events) = collector.channel(limit(64));
    let mut cfg = config();
    cfg.diagnostics = Some(sink);
    let agent = agent(usage, fail);
    let request = request(model);
    let (outcome, ()) = tokio::join!(agent.invoke(request, cfg), collector.collect(events));
    outcome
}
#[tokio::test]
async fn nested_trace() {
    let usage = Some(Usage {
        input_tokens: 12,
        output_tokens: 3,
    });
    for (model, usage, expected) in [
        ("orders-2026-01", usage, Some(7500)),
        ("unknown-price", usage, None),
        ("orders-2026-01", None, None),
    ] {
        tokio::time::pause();
        let mut collector = Collector::new("tenant-a", limit(32), prices());
        assert!(
            observed(model, usage, true, &mut collector)
                .await
                .unwrap_err()
                .to_string()
                .contains(SECRET)
        );
        tokio::time::resume();
        let spans = collector.spans();
        let span = |kind| spans.iter().find(|s| s.kind == kind).unwrap();
        let run = span(Kind::Run);
        let model_span = span(Kind::Model);
        let tool = span(Kind::Tool);
        assert_eq!(run.parent_run.as_deref(), Some("parent"));
        assert_eq!(
            (&run.tenant[..], &run.thread[..], &run.run[..]),
            ("tenant-a", "orders", "child")
        );
        for (child, node, step) in [(model_span, "model", 1), (tool, "tools", 2)] {
            let parent = spans
                .iter()
                .find(|s| Some(&s.span_id) == child.parent_span_id.as_ref())
                .unwrap();
            assert_eq!(
                (parent.kind, parent.name.as_str(), child.step),
                (Kind::Node, node, step)
            );
            assert_eq!(parent.parent_span_id.as_ref(), Some(&run.span_id));
            assert_eq!(child.trace_id, run.trace_id);
        }
        assert_eq!(tool.call_id.as_deref(), Some("call-23"));
        assert_eq!(
            (tool.outcome, run.outcome),
            (Outcome::Failed, Outcome::Failed)
        );
        assert_eq!(model_span.duration_nanos, 5_000_000);
        assert_eq!(tool.duration_nanos, 9_000_000);
        assert_eq!(model_span.input_tokens, usage.map(|u| u.input_tokens));
        assert_eq!(model_span.output_tokens, usage.map(|u| u.output_tokens));
        assert_eq!(model_span.cost.as_ref().map(|c| c.nanos), expected);
        if let Some(cost) = &model_span.cost {
            assert_eq!(
                (
                    &cost.price_version[..],
                    &cost.source[..],
                    &cost.currency[..]
                ),
                ("fixture-2026-01", "ironweave fixture pricing", "USD")
            );
        }
        #[cfg(feature = "otlp")]
        if expected.is_some() {
            export_nested(spans).await;
        }
        assert!(spans.iter().any(|s| s.kind == Kind::Progress));
        assert!(!serde_json::to_string(spans).unwrap().contains(SECRET));
        println!(
            "model={model} usage={usage:?} cost_nanos={expected:?} child={} tool={} model_ns={} tool_ns={} status={:?}",
            run.span_id, tool.span_id, model_span.duration_nanos, tool.duration_nanos, tool.outcome
        );
    }
}

#[tokio::test(start_paused = true)]
async fn failed_export() {
    use std::sync::Mutex;
    let (release, gate) = tokio::sync::watch::channel(false);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let capture = sent.clone();
    let queue = ExportQueue::spawn(limit(1), Duration::from_secs(8), move |span| {
        let mut gate = gate.clone();
        let capture = capture.clone();
        async move {
            capture
                .lock()
                .unwrap()
                .push(serde_json::to_string(&span).unwrap());
            gate.wait_for(|open| *open).await.unwrap();
            Err(ExportError::Unavailable)
        }
    });
    let mut collector = Collector::new("tenant-a", limit(32), prices()).with_exporter(queue);
    let observed = tokio::time::timeout(
        Duration::from_secs(2),
        observed("orders-2026-01", None, false, &mut collector),
    )
    .await
    .unwrap()
    .unwrap();
    let plain = agent(None, false)
        .invoke(request("orders-2026-01"), config())
        .await
        .unwrap();
    assert_eq!(observed, plain);
    assert_eq!(
        observed.messages.last().unwrap().content,
        [ContentBlock::text("done")]
    );
    let waiting = collector.export_status().unwrap();
    assert!(waiting.dropped > 0);
    assert_eq!(waiting.delivered + waiting.failed, 0);
    assert_eq!(collector.missed_events(), 0);
    release.send(true).unwrap();
    let end = collector.finish_export().await.unwrap();
    assert_eq!(end.failed + end.dropped, collector.spans().len() as u64);
    assert_eq!(end.last_error, Some(ExportError::Unavailable));
    assert!(!format!("{end:?}").contains(SECRET));
    assert!(
        sent.lock()
            .unwrap()
            .iter()
            .all(|record| !record.contains(SECRET))
    );
    assert!(
        !serde_json::to_string(collector.spans())
            .unwrap()
            .contains(SECRET)
    );
    println!(
        "run result matches detached run; local spans={} export status={end:?}",
        collector.spans().len()
    );
}

#[cfg(feature = "otlp")]
async fn export_nested(spans: &std::collections::VecDeque<Span>) {
    let server = ironweave_testkit::http::Loopback::bind().await.unwrap();
    let exporter = OtlpHttp::new(
        &format!("http://{}/v1/traces", server.address().unwrap()),
        None,
    )
    .unwrap();
    for span in spans {
        let receive = async {
            let mut request = server.receive().await.unwrap();
            let wire: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
            assert!(!String::from_utf8_lossy(&request.body).contains(SECRET));
            let actual = &wire["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
            assert_eq!(actual["traceId"], span.trace_id);
            assert_eq!(actual["spanId"], span.span_id);
            assert_eq!(actual["parentSpanId"], json!(span.parent_span_id));
            assert_eq!(
                actual["status"]["code"],
                if span.outcome == Outcome::Succeeded {
                    1
                } else {
                    2
                }
            );
            println!("OTLP {}", String::from_utf8_lossy(&request.body));
            request.start(200, "application/json").await.unwrap();
            request.write(b"{}").await.unwrap();
        };
        let (sent, ()) = tokio::join!(exporter.export(span), receive);
        sent.unwrap();
    }
}
