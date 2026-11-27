use super::*;

pub(super) async fn permissions() {
    let workspace = Workspace::default();
    workspace.put("orders/42", "paid").unwrap();
    workspace.put("billing/card", "private card").unwrap();
    let mut tools = ToolRegistry::default();
    workspace.grant_read(&mut tools, ["orders/42"]).unwrap();
    workspace.grant_write(&mut tools, ["orders/42"]).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    tools
        .register_dynamic(
            ToolDefinition {
                name: "issue_refund".into(),
                description: "refund".into(),
                parameters: json!({"type":"object"}),
                strict: false,
            },
            {
                let count = count.clone();
                move |_, _, _| {
                    count.fetch_add(1, Ordering::SeqCst);
                    async { Ok(ToolOutput::new("refund")) }
                }
            },
        )
        .unwrap();
    let denied = asks("issue_refund", json!({}));
    let crossed = asks("workspace_read", json!({"key":"billing/card"}));
    let mut other = ToolRegistry::default();
    workspace.grant_read(&mut other, ["orders/42"]).unwrap();
    let mut session = Harness::new(
        identity(),
        Budget::new(4, 2),
        BTreeMap::from([
            (
                "lookup".into(),
                specialist("lookup", denied, tools, &["workspace_read"]),
            ),
            (
                "cross".into(),
                specialist("lookup", crossed, other, &["workspace_read"]),
            ),
        ]),
    );
    for (name, grant, expected) in [
        ("lookup", Budget::new(2, 1), "issue_refund"),
        ("cross", Budget::new(2, 1), "workspace_read"),
    ] {
        let err = session
            .route([Assignment::new(name, "inspect", grant)])
            .unwrap()
            .wait()
            .await
            .unwrap_err();
        assert!(
            matches!(&err,HarnessError::Agent(AgentError::Tool(ToolError::Denied(tool))) if tool == expected),
            "{err}"
        );
    }
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert!(session.history().is_empty());
    assert!(matches!(
        session.route([Assignment::new("lookup", "again", Budget::new(1, 0))]),
        Err(HarnessError::Budget)
    ));
    println!(
        "Cross-workspace read and refund denied. Zero refund dispatches and zero failed child records."
    );
}

pub(super) async fn cancellation() {
    use ironweave::middleware::{Middleware, PolicyContext};
    use ironweave_runtime::RunError;
    use std::sync::Mutex;
    #[derive(Default)]
    struct Outcomes(Mutex<Vec<(RunIdentity, RunStatus)>>);
    impl Middleware for Outcomes {
        fn after_run(&self, ctx: &PolicyContext, status: &RunStatus) {
            self.0
                .lock()
                .unwrap()
                .push((ctx.identity().clone(), status.clone()));
        }
    }
    let mut hanging = Fixture::new(vec![ModelEvent::Completed(response(vec![
        ContentBlock::text("too late"),
    ]))]);
    hanging.finish = Some(Arc::new(tokio::sync::Notify::new()));
    let first = Arc::new(hanging);
    let mut second = Fixture::new(vec![ModelEvent::Completed(response(vec![
        ContentBlock::text("too late"),
    ]))]);
    second.finish = Some(Arc::new(tokio::sync::Notify::new()));
    let second = Arc::new(second);
    let outcomes = Arc::new(Outcomes::default());
    let mut session = Harness::new(
        identity(),
        Budget::new(2, 0),
        [("a", first.clone()), ("b", second.clone())]
            .into_iter()
            .map(|(name, model)| {
                let agent =
                    Agent::new(model, ToolRegistry::default()).with_middleware(outcomes.clone());
                (
                    name.into(),
                    Specialist::new(
                        agent,
                        model_id(),
                        "wait",
                        ToolContext::new("parent", [] as [&str; 0]),
                    ),
                )
            })
            .collect(),
    );
    let parent = session.cancellation();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let waiting = tokio::spawn(async move {
            let batch = session
                .route(["a", "b"].map(|name| Assignment::new(name, "wait", Budget::new(1, 0))))
                .unwrap();
            assert!(matches!(
                batch.wait().await,
                Err(HarnessError::Agent(AgentError::Run(RunError::Cancelled)))
            ));
            assert!(session.history().is_empty());
            assert!(matches!(
                session.route([Assignment::new("a", "later", Budget::new(1, 0))]),
                Err(HarnessError::Cancelled)
            ));
        });
        while first.requests.lock().unwrap().is_empty()
            || second.requests.lock().unwrap().is_empty()
        {
            tokio::task::yield_now().await;
        }
        parent.cancel();
        waiting.await.unwrap();
    })
    .await
    .unwrap();
    let done = outcomes.0.lock().unwrap();
    assert_eq!(done.len(), 2);
    assert_ne!(done[0].0.run, done[1].0.run);
    assert!(
        done.iter()
            .all(|(id, status)| id.parent.as_deref() == Some("order-42")
                && status == &RunStatus::Failed(RunError::Cancelled))
    );
    println!("Joined two graph runs after cancellation: {done:?}");
}

/// Cancellation can arrive after children finish but before the parent merges.
#[tokio::test]
async fn cancel_before_merge() {
    use ironweave::middleware::{Middleware, PolicyContext};
    struct Finished(tokio::sync::Notify);
    impl Middleware for Finished {
        fn after_run(&self, _: &PolicyContext, status: &RunStatus) {
            if *status == RunStatus::Succeeded {
                self.0.notify_one();
            }
        }
    }
    let done = Arc::new(Finished(tokio::sync::Notify::new()));
    let reply = Arc::new(Fixture::new(vec![ModelEvent::Completed(response(vec![
        ContentBlock::text("shipment found"),
    ]))]));
    let agent = Agent::new(reply, ToolRegistry::default()).with_middleware(done.clone());
    let orders = Specialist::new(
        agent,
        model_id(),
        "lookup",
        ToolContext::new("parent", [] as [&str; 0]),
    );
    let mut session = Harness::new(
        identity(),
        Budget::new(1, 0),
        BTreeMap::from([("orders".into(), orders)]),
    );
    let parent = session.cancellation();
    let batch = session
        .route([Assignment::new("orders", "#42", Budget::new(1, 0))])
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), done.0.notified())
        .await
        .unwrap();
    parent.cancel();
    let result = batch.wait().await;
    assert!(matches!(result, Err(HarnessError::Cancelled)), "{result:?}");
    assert!(session.history().is_empty());
}
