#[path = "order_agent/fixture.rs"]
mod fixture;
use fixture::*;
use ironweave::{agent::*, *};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::sync::{Arc, Mutex};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Lookup {
    #[schemars(length(min = 1))]
    order: String,
}

#[tokio::test]
async fn interleaved_tools() {
    let mut states = Vec::new();
    for stream_run in [false, true] {
        let model = Arc::new(Fixture::new(vec![
            delta(0, "a", r#"{"order":"#),
            delta(1, "b", r#"{"order":"#),
            delta(1, "b", r#""B"}"#),
            delta(0, "a", r#""A"}"#),
            ModelEvent::Completed(response(vec![
                call("a", "lookup", json!({"order":"A"})),
                call("b", "lookup", json!({"order":"B"})),
                ContentBlock::HostedTool {
                    provider: "fixture".into(),
                    kind: "lookup".into(),
                    id: "remote".into(),
                    data: json!("already done"),
                },
            ])),
        ]));
        let receiver = Arc::new(Mutex::new(Vec::new()));
        let finished_b = Arc::new(tokio::sync::Notify::new());
        let mut tools = ToolRegistry::default();
        tools
            .register("lookup", "Get an order", {
                let receiver = receiver.clone();
                move |input: Lookup, ctx: ToolContext| {
                    let receiver = receiver.clone();
                    let finished_b = finished_b.clone();
                    async move {
                        if input.order == "A" {
                            finished_b.notified().await;
                        }
                        receiver.lock().unwrap().push(input.order.clone());
                        ctx.progress(json!({"looked_up":input.order}));
                        if input.order == "B" {
                            finished_b.notify_one();
                        }
                        let mut out =
                            ToolOutput::new(format!("{}:{}", ctx.principal(), input.order));
                        out.updates.insert(input.order, json!(true));
                        Ok(out)
                    }
                }
            })
            .unwrap();
        let agent = Agent::new(model.clone(), tools);
        let result = if stream_run {
            let (run, mut observer) = agent.stream(request(), config()).unwrap();
            let mut sequence = 0;
            let mut committed = vec![];
            let mut progress = Vec::new();
            while let Some(event) = observer.recv().await.unwrap() {
                sequence += 1;
                assert_eq!(event.sequence, sequence);
                match event.kind {
                    EventKind::Committed => committed.push(event.step),
                    EventKind::Custom { payload, .. } => progress.push(payload),
                    EventKind::Terminal(RunStatus::Succeeded) => break,
                    other => panic!("{other:?}"),
                }
            }
            assert_eq!(committed, [1, 2, 3]);
            assert!(progress.iter().any(|p| p["kind"] == "tool_arguments_delta"));
            assert!(progress.iter().any(|p| p["data"]["looked_up"] == "B"));
            run.wait().await.unwrap()
        } else {
            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                agent.invoke(request(), config()),
            )
            .await
            .unwrap()
            .unwrap()
        };
        assert_eq!(*receiver.lock().unwrap(), ["B", "A"]);
        assert_eq!(result.updates["A"], true);
        assert_eq!(
            result.messages.last().unwrap().content,
            [ContentBlock::text("both found")]
        );
        let requests = model.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let results = requests[1]
            .messages
            .iter()
            .flat_map(|m| &m.content)
            .filter_map(|b| match b {
                ContentBlock::ToolResult { call_id, output } => {
                    Some((call_id.as_str(), output.as_str()))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(results, [("a", "customer:A"), ("b", "customer:B")]);
        println!("stream={stream_run}: receiver B then A, correlated results {results:?}");
        states.push(result);
    }
    assert_eq!(states[0], states[1]);
}

#[tokio::test]
async fn invalid_or_incomplete() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let valid = call("v", "lookup", json!({"order":"V"}));
    let complete = |next| ModelEvent::Completed(response(vec![valid.clone(), next]));
    let cases = [
        (
            "invalid",
            vec![complete(call("x", "lookup", json!({"order":7})))],
        ),
        (
            "schema",
            vec![complete(call("x", "lookup", json!({"order":""})))],
        ),
        ("unknown", vec![complete(call("x", "invented", json!({})))]),
        (
            "denied",
            vec![complete(call("x", "secret", json!({"order":"X"})))],
        ),
        ("truncated", vec![delta(0, "v", r#"{"order":"#)]),
        (
            "mismatch",
            vec![
                delta(0, "v", r#"{"order":"B"}"#),
                ModelEvent::Completed(response(vec![valid.clone()])),
            ],
        ),
        (
            "changed identity",
            vec![
                delta(0, "v", r#"{"order":"V"}"#),
                delta(0, "x", r#"{"order":"X"}"#),
                complete(call("x", "lookup", json!({"order":"X"}))),
            ],
        ),
    ];
    for (case, events) in cases {
        let count = Arc::new(AtomicUsize::new(0));
        let mut tools = ToolRegistry::default();
        for name in ["lookup", "secret"] {
            let count = count.clone();
            tools
                .register(name, "get", move |_: Lookup, _| {
                    count.fetch_add(1, Ordering::SeqCst);
                    async { Ok(ToolOutput::new("unexpected")) }
                })
                .unwrap();
        }
        let model = Arc::new(Fixture::new(events));
        let error = Agent::new(model.clone(), tools)
            .invoke(request(), config())
            .await
            .expect_err(case);
        match (case, &error) {
            ("schema" | "invalid", AgentError::Tool(ToolError::Arguments(_)))
            | ("unknown", AgentError::Tool(ToolError::Unknown(_)))
            | ("denied", AgentError::Tool(ToolError::Denied(_)))
            | (
                "truncated" | "mismatch" | "changed identity",
                AgentError::Model(ModelError::InvalidResponse { .. }),
            ) => {}
            _ => panic!("{case}: {error}"),
        }
        assert_eq!(count.load(Ordering::SeqCst), 0, "{case}");
        assert_eq!(model.requests.lock().unwrap()[0].options.tools.len(), 1);
        println!("{case}: {error}, zero dispatched");
    }
    let mut fixture = Fixture::new(vec![ModelEvent::Completed(response(vec![valid]))]);
    fixture.repeat = true;
    let model = Arc::new(fixture);
    let mut tools = ToolRegistry::default();
    tools
        .register("lookup", "get", |_: Lookup, _| async {
            Ok(ToolOutput::new("open"))
        })
        .unwrap();
    let mut cfg = config();
    cfg.model_call_budget = 2;
    let error = Agent::new(model.clone(), tools)
        .invoke(request(), cfg)
        .await
        .unwrap_err();
    assert!(matches!(error, AgentError::ModelCallBudget));
    assert_eq!(model.requests.lock().unwrap().len(), 2);
    println!("stopped at two model calls");
}

#[tokio::test]
async fn host_supplies_external_result_for_the_registered_call() {
    let model = Arc::new(Fixture::new(vec![ModelEvent::Completed(response(vec![
        call("outside", "lookup", json!({"order":"A"})),
    ]))]));
    let mut tools = ToolRegistry::default();
    tools
        .register_external::<Lookup>("lookup", "Retrieve the externally verified order")
        .unwrap();
    let mut cfg = config();
    cfg.context = cfg.context.with_external_result(
        "outside",
        "lookup",
        json!({"order":"A"}),
        ToolOutput::new("from receiver"),
    );
    let result = Agent::new(model, tools)
        .invoke(request(), cfg)
        .await
        .unwrap();
    assert_eq!(
        result.messages[2].content,
        [ContentBlock::ToolResult {
            call_id: "outside".into(),
            output: "from receiver".into()
        }]
    );
}

#[tokio::test]
async fn live_text_reaches_observer_before_model_completion() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let mut fixture = Fixture::new(vec![
        ModelEvent::TextDelta {
            output_index: 0,
            content_index: 0,
            delta: "found".into(),
        },
        ModelEvent::Completed(response(vec![ContentBlock::text("found")])),
    ]);
    fixture.finish = Some(gate.clone());
    let (run, mut events) = Agent::new(Arc::new(fixture), ToolRegistry::default())
        .stream(request(), config())
        .unwrap();
    let event = tokio::time::timeout(std::time::Duration::from_secs(2), events.recv())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(event.step, 0);
    assert!(
        matches!(event.kind,EventKind::Custom{node,payload} if node=="model" && payload["kind"]=="text_delta" && payload["delta"]=="found")
    );
    gate.notify_one();
    assert_eq!(run.wait().await.unwrap().model_calls, 1);
}
