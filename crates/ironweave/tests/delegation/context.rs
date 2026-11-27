use super::*;

#[tokio::test]
async fn offloaded_context() {
    let workspace = Workspace::default();
    let plan = PlanningList::default();
    let mut tools = ToolRegistry::default();
    workspace.grant_write(&mut tools, ["notes"]).unwrap();
    plan.register(&mut tools).unwrap();
    let writer = Arc::new(Fixture::new(vec![ModelEvent::Completed(response(vec![
        call(
            "w",
            "workspace_write",
            json!({"key":"notes","value":"package at depot"}),
        ),
        call(
            "p",
            "plan",
            json!({"steps":["contact depot", "notify customer"]}),
        ),
    ]))]));
    let mut read_tools = ToolRegistry::default();
    workspace.grant_read(&mut read_tools, ["notes"]).unwrap();
    plan.register(&mut read_tools).unwrap();
    let reader = Arc::new(Fixture::new(vec![ModelEvent::Completed(response(vec![
        call("r", "workspace_read", json!({"key":"notes"})),
        call("p", "plan", json!({})),
    ]))]));
    let mut session = Harness::new(
        identity(),
        Budget::new(4, 4),
        BTreeMap::from([
            (
                "writer".into(),
                specialist("write", writer, tools, &["workspace_write", "plan"]),
            ),
            (
                "reader".into(),
                specialist(
                    "read",
                    reader.clone(),
                    read_tools,
                    &["workspace_read", "plan"],
                ),
            ),
        ]),
    );
    for who in ["writer", "reader"] {
        session
            .route([Assignment::new(who, "support", Budget::new(2, 2))])
            .unwrap()
            .wait()
            .await
            .unwrap();
    }
    let reads = reader.requests.lock().unwrap();
    let results = reads[1]
        .messages
        .iter()
        .filter(|m| m.role == Role::Tool)
        .flat_map(|m| &m.content)
        .collect::<Vec<_>>();
    assert_eq!(
        results,
        [
            &ContentBlock::ToolResult {
                call_id: "r".into(),
                output: "package at depot".into()
            },
            &ContentBlock::ToolResult {
                call_id: "p".into(),
                output: r#"["contact depot","notify customer"]"#.into()
            }
        ]
    );
    assert_eq!(plan.steps().unwrap(), ["contact depot", "notify customer"]);
    assert_eq!(
        workspace.get("notes").unwrap().as_deref(),
        Some("package at depot")
    );
    assert_eq!(
        session
            .history()
            .iter()
            .map(|c| c.summary.as_str())
            .collect::<Vec<_>>(),
        ["both found", "both found"]
    );
}

#[tokio::test]
async fn allocated_child_budgets() {
    for (budget, expected_model) in [(Budget::new(1, 1), true), (Budget::new(2, 0), false)] {
        let model = asks("lookup", json!({}));
        let mut tools = ToolRegistry::default();
        let count = Arc::new(AtomicUsize::new(0));
        tools
            .register_dynamic(
                ToolDefinition {
                    name: "lookup".into(),
                    description: "lookup".into(),
                    parameters: json!({"type":"object"}),
                    strict: false,
                },
                {
                    let count = count.clone();
                    move |_, _, _| {
                        count.fetch_add(1, Ordering::SeqCst);
                        async { Ok(ToolOutput::new("paid")) }
                    }
                },
            )
            .unwrap();
        let mut session = Harness::new(
            identity(),
            budget,
            BTreeMap::from([(
                "orders".into(),
                specialist("orders", model.clone(), tools, &["lookup"]),
            )]),
        );
        // Invalid batch cannot spend the valid first reservation or start its model.
        let invalid = session.route([
            Assignment::new("orders", "first", budget),
            Assignment::new("orders", "another", Budget::new(1, 0)),
        ]);
        assert!(matches!(invalid, Err(HarnessError::Budget)));
        assert!(model.requests.lock().unwrap().is_empty());
        let err = session
            .route([Assignment::new("orders", "lookup", budget)])
            .unwrap()
            .wait()
            .await
            .unwrap_err();
        match (expected_model, err) {
            (true, HarnessError::Agent(AgentError::ModelCallBudget))
            | (false, HarnessError::Agent(AgentError::ToolCallBudget)) => {}
            (_, e) => panic!("{e}"),
        }
        assert_eq!(model.requests.lock().unwrap().len(), 1);
        assert_eq!(count.load(Ordering::SeqCst), usize::from(expected_model));
    }
}
