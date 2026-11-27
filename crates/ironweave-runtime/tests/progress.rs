use ironweave_runtime::*;
use serde_json::json;
use std::sync::Arc;
use tokio::sync::{Notify, mpsc};

#[tokio::test]
async fn progress_precedes_commit_and_expires_with_node() {
    let mut graph = GraphBuilder::<u64>::new("progress", "v1");
    let (sender, mut retained) = mpsc::channel(1);
    let release = Arc::new(Notify::new());
    graph
        .node("work", [], {
            let release = release.clone();
            move |ctx| {
                let release = release.clone();
                let sender = sender.clone();
                async move {
                    ctx.progress.emit(json!("working"));
                    sender.send(ctx.progress).await.unwrap();
                    release.notified().await;
                    Ok(NodeOutput {
                        writes: State::from([("count".into(), 1)]),
                        next: vec![],
                    })
                }
            }
        })
        .unwrap();
    let (run, mut observer) = graph.compile("work").unwrap().start(
        RunIdentity {
            thread: "t".into(),
            run: "r".into(),
            parent: None,
        },
        State::new(),
        RunLimits::default(),
    );
    let event = observer.recv().await.unwrap().unwrap();
    assert_eq!(
        event.kind,
        EventKind::Custom {
            node: "work".into(),
            payload: json!("working")
        }
    );
    assert_eq!(event.sequence, 1);
    assert!(event.state.is_empty());
    let saved = retained.recv().await.unwrap();
    release.notify_one();
    assert_eq!(run.wait().await.status, RunStatus::Succeeded);
    saved.emit(json!("late"));
    assert_eq!(observer.recv().await.unwrap().unwrap().state["count"], 1);
    assert_eq!(
        observer.recv().await.unwrap().unwrap().kind,
        EventKind::Terminal(RunStatus::Succeeded)
    );
    assert!(observer.recv().await.unwrap().is_none());
}
