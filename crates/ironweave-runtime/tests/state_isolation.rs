use ironweave_runtime::{GraphBuilder, NodeOutput, RunError, RunIdentity, RunStatus, State};
use serde_json::{Value, json};
use std::sync::Arc;

#[tokio::test]
async fn failed_structured_edit_preserves_committed_and_retained_revisions() {
    let mut graph = GraphBuilder::<Value>::new("orders", "orders-1");
    graph
        .node("approve", ["fail"], |ctx| async move {
            let mut order = ctx.state["order"].clone();
            order["status"] = json!("approved");
            Ok(NodeOutput {
                writes: State::from([("order".into(), order)]),
                next: vec!["fail".into()],
            })
        })
        .unwrap();
    graph
        .node("fail", [], |mut ctx| async move {
            Arc::make_mut(&mut ctx.state).get_mut("order").unwrap()["lines"][0]["quantity"] =
                json!(99);
            Err(RunError::Node("rejected".into()))
        })
        .unwrap();
    let mut order = json!({"status":"draft","lines":[{"quantity":1}]});
    let initial = State::from([("order".into(), order.clone())]);
    let identity = RunIdentity {
        thread: "orders".into(),
        run: "review".into(),
        parent: None,
    };
    let (run, mut events) =
        graph
            .compile("approve")
            .unwrap()
            .start(identity, initial, Default::default());
    let prior = run.snapshot();
    order["lines"][0]["quantity"] = json!(77);

    let end = run.wait().await;
    let mut event = events.recv().await.unwrap().unwrap();
    Arc::make_mut(&mut event.state).get_mut("order").unwrap()["status"] = json!("observer edit");
    assert_eq!(
        end.status,
        RunStatus::Failed(RunError::Node("rejected".into()))
    );
    assert_eq!(end.step, 1);
    assert_eq!(
        end.state["order"],
        json!({"status":"approved","lines":[{"quantity":1}]})
    );
    assert_eq!(events.resync().state["order"], end.state["order"]);
    assert_eq!(
        prior.state["order"],
        json!({"status":"draft","lines":[{"quantity":1}]})
    );
    println!(
        "Initial {:?}, terminal {:?}, host quantity {}, observer status {}",
        prior.state, end.state, order["lines"][0]["quantity"], event.state["order"]["status"]
    );
}
