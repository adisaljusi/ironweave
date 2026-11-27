#![cfg(feature = "agent")]
use ironweave::{agent::*, harness::*, *};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

fn identity() -> RunIdentity {
    RunIdentity {
        thread: "support".into(),
        run: "order-42".into(),
        parent: None,
    }
}

fn model_id() -> ModelId {
    ModelId::from_config(Some("orders")).unwrap()
}

fn specialist(
    prompt: &str,
    adapter: Arc<dyn ModelAdapter>,
    tools: ToolRegistry,
    allowed: &[&str],
) -> Specialist {
    Specialist::new(
        Agent::new(adapter, tools),
        model_id(),
        prompt,
        ToolContext::new("customer-42", allowed.iter().copied()),
    )
}

#[path = "order_agent/fixture.rs"]
#[allow(dead_code)]
mod fixture;
use fixture::{Fixture, call, response};
use serde_json::json;

#[tokio::test]
async fn specialist_handoff() {
    let loaded = Arc::new(AtomicUsize::new(0));
    let orders = Arc::new(Fixture::new(vec![ModelEvent::Completed(response(vec![
        call("a", "lookup", json!({})),
    ]))]));
    let returns = Arc::new(Fixture::new(vec![ModelEvent::Completed(response(vec![
        ContentBlock::text("eligible"),
    ]))]));
    let mut tools = ToolRegistry::default();
    tools
        .register_dynamic(
            ToolDefinition {
                name: "lookup".into(),
                description: "lookup".into(),
                parameters: json!({"type":"object"}),
                strict: false,
            },
            |_, _, _| async { Ok(ToolOutput::new("private receiver notes")) },
        )
        .unwrap();
    let mut return_tools = ToolRegistry::default();
    return_tools
        .register_dynamic(
            ToolDefinition {
                name: "policy".into(),
                description: "policy".into(),
                parameters: json!({"type":"object"}),
                strict: false,
            },
            |_, _, _| async { Ok(ToolOutput::new("policy")) },
        )
        .unwrap();
    let returns_agent = specialist("Review returns", returns.clone(), return_tools, &["policy"])
        .with_instruction("holiday", {
            let loaded = loaded.clone();
            move || {
                loaded.fetch_add(1, Ordering::SeqCst);
                Ok("Use the holiday window".into())
            }
        });
    let mut session = Harness::new(
        identity(),
        Budget::new(4, 1),
        BTreeMap::from([
            (
                "orders".into(),
                specialist("Check order", orders.clone(), tools, &["lookup"]),
            ),
            ("returns".into(), returns_agent),
        ]),
    );
    let children = session
        .route([
            Assignment::new("orders", "lookup #42", Budget::new(2, 1)),
            Assignment::new("returns", "return window?", Budget::new(1, 0)),
        ])
        .unwrap()
        .wait()
        .await
        .unwrap();
    assert_eq!(
        children
            .iter()
            .map(|c| c.summary.as_str())
            .collect::<Vec<_>>(),
        ["both found", "eligible"]
    );
    assert_ne!(children[0].identity.run, children[1].identity.run);
    assert!(
        children
            .iter()
            .all(|c| c.identity.parent.as_deref() == Some("order-42"))
    );
    assert_eq!(loaded.load(Ordering::SeqCst), 0);
    assert_eq!(session.history(), children);
    session.handoff("returns").unwrap();
    session
        .next_turn("exchange?", Budget::new(1, 0), Some("holiday"))
        .unwrap()
        .wait()
        .await
        .unwrap();
    assert_eq!(loaded.load(Ordering::SeqCst), 1);
    let system = |s| Message {
        role: Role::System,
        content: vec![ContentBlock::text(s)],
    };
    let order_calls = orders.requests.lock().unwrap();
    assert_eq!(
        order_calls[0].messages,
        [system("Check order"), Message::user("lookup #42")]
    );
    assert_eq!(order_calls[0].options.tools[0].name, "lookup");
    assert!(format!("{:?}", order_calls[1].messages).contains("private receiver notes"));
    let return_calls = returns.requests.lock().unwrap();
    assert_eq!(
        return_calls[0].messages,
        [system("Review returns"), Message::user("return window?")]
    );
    assert_eq!(
        return_calls[1].messages,
        [
            system("Review returns"),
            system("Use the holiday window"),
            Message::user("exchange?")
        ]
    );
    assert_eq!(
        return_calls[1]
            .options
            .tools
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["policy"]
    );
    assert_eq!(session.history().len(), 3);
    assert!(!format!("{:?}", session.history()).contains("private receiver notes"));
    println!(
        "parent {} retained child summaries {:?}",
        identity().run,
        session.history()
    );
}

fn asks(name: &str, args: serde_json::Value) -> Arc<Fixture> {
    Arc::new(Fixture::new(vec![ModelEvent::Completed(response(vec![
        call("request", name, args),
    ]))]))
}

#[tokio::test]
async fn restricted_child() {
    restrictions::permissions().await;
    restrictions::cancellation().await;
}

#[path = "delegation/context.rs"]
mod context;
#[path = "delegation/restrictions.rs"]
mod restrictions;
