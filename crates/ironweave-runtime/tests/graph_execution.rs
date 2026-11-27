#[path = "graph_execution/cancellation.rs"]
mod cancellation;

use ironweave_runtime::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use std::{collections::BTreeMap, num::NonZeroUsize, sync::Arc};
use tokio::sync::{Notify, mpsc};

async fn arrival<T>(arrivals: &mut mpsc::UnboundedReceiver<T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), arrivals.recv())
        .await
        .expect("branch did not start")
        .expect("run ended")
}

fn id() -> RunIdentity {
    RunIdentity {
        thread: "thread".into(),
        run: "run".into(),
        parent: Some("parent".into()),
    }
}

fn write(key: &str, value: &str, next: &[&str]) -> NodeOutput<String> {
    NodeOutput {
        writes: BTreeMap::from([(key.into(), value.into())]),
        next: next.iter().map(|s| s.to_string()).collect(),
    }
}

#[tokio::test(start_paused = true)]
async fn parallel_join() {
    for first in [0, 1] {
        let mut builder = GraphBuilder::new("orders-v1", "state-v2");
        builder
            .reducer("joined", |a: &String, b| Ok(format!("{a}{b}")))
            .unwrap();
        builder
            .node("start", ["A", "B", "C"], |_| async {
                Ok(NodeOutput::route(["A", "B", "C"]))
            })
            .unwrap();
        let gates = [
            Arc::new(Notify::new()),
            Arc::new(Notify::new()),
            Arc::new(Notify::new()),
        ];
        let (started, mut arrivals) = mpsc::unbounded_channel();
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        for (i, name) in ["A", "B", "C"].into_iter().enumerate() {
            let gate = gates[i].clone();
            let (active, peak) = (active.clone(), peak.clone());
            let started = started.clone();
            builder
                .node(name, ["join"], move |ctx| {
                    let gate = gate.clone();
                    let (active, peak) = (active.clone(), peak.clone());
                    let started = started.clone();
                    async move {
                        assert_eq!(ctx.state["joined"], ">");
                        peak.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        started.send(i).unwrap();
                        gate.notified().await;
                        active.fetch_sub(1, Ordering::SeqCst);
                        Ok(write("joined", name, &["join"]))
                    }
                })
                .unwrap();
        }
        builder
            .node("join", ["pass", "fail"], |ctx| async move {
                Ok(NodeOutput::route([if ctx.state["joined"] == ">ABC" {
                    "pass"
                } else {
                    "fail"
                }]))
            })
            .unwrap();
        for name in ["pass", "fail"] {
            builder
                .node(
                    name,
                    [],
                    move |_| async move { Ok(write("verdict", name, &[])) },
                )
                .unwrap();
        }
        let graph = builder.compile("start").unwrap();
        let limits = RunLimits {
            concurrency: NonZeroUsize::new(2).unwrap(),
            ..Default::default()
        };
        let (run, mut events) = graph.start(
            id(),
            BTreeMap::from([("joined".into(), ">".into())]),
            limits,
        );
        let mut initial = vec![arrival(&mut arrivals).await, arrival(&mut arrivals).await];
        initial.sort();
        assert_eq!(initial, [0, 1]);

        gates[first].notify_one();
        assert_eq!(arrival(&mut arrivals).await, 2);
        gates[1 - first].notify_one();
        gates[2].notify_one();
        let end = run.wait().await;
        assert_eq!(end.status, RunStatus::Succeeded);
        assert_eq!(end.state["verdict"], "pass");
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(end.step, 4);
        assert_eq!(
            (&*end.graph_revision, &*end.schema_revision),
            ("orders-v1", "state-v2")
        );
        let mut seen = Vec::new();
        while let Some(event) = events.recv().await.unwrap() {
            assert_eq!(event.identity, id());
            assert_eq!(
                event.state["joined"],
                if event.step == 1 { ">" } else { ">ABC" }
            );
            seen.push((event.sequence, event.step, event.kind));
        }
        assert_eq!(
            seen,
            vec![
                (1, 1, EventKind::Committed),
                (2, 2, EventKind::Committed),
                (3, 3, EventKind::Committed),
                (4, 4, EventKind::Committed),
                (5, 4, EventKind::Terminal(RunStatus::Succeeded))
            ]
        );
        println!(
            "Released {} first, peak {}, state {:?}, events {:?}",
            ["A", "B"][first],
            peak.load(Ordering::SeqCst),
            end.state,
            seen
        );
    }
}

#[tokio::test(start_paused = true)]
async fn conflict_and_cancel() {
    let mut graph = GraphBuilder::new("rev", "schema");
    graph
        .node("fork", ["left", "right"], |_| async {
            Ok(write("committed", "yes", &["left", "right"]))
        })
        .unwrap();
    for name in ["left", "right"] {
        graph
            .node(name, [], move |_| async move {
                let mut out = write("same", name, &[]);
                out.writes.insert(name.into(), "leaked".into());
                Ok(out)
            })
            .unwrap();
    }
    let (run, mut observer) =
        graph
            .compile("fork")
            .unwrap()
            .start(id(), State::new(), RunLimits::default());
    let end = run.wait().await;
    assert_eq!(
        end.status,
        RunStatus::Failed(RunError::Conflict("same".into()))
    );
    assert_eq!(
        *end.state,
        BTreeMap::from([("committed".into(), "yes".into())])
    );
    assert_eq!(end.step, 1);
    assert_eq!(
        observer.recv().await.unwrap().unwrap().kind,
        EventKind::Committed
    );
    assert_eq!(
        observer.recv().await.unwrap().unwrap().kind,
        EventKind::Terminal(end.status.clone())
    );
    assert!(observer.recv().await.unwrap().is_none());
    println!("Conflict {:?}, retained {:?}", end.status, end.state);
    cancellation::stop_during_fanout().await;

    let mut graph = GraphBuilder::new("loop", "schema");
    graph
        .node("repeat", ["repeat"], |ctx| async move {
            Ok(write(
                "value",
                &format!("{}!", ctx.state.get("value").map_or("", String::as_str)),
                &["repeat"],
            ))
        })
        .unwrap();
    let (run, mut observer) = graph.compile("repeat").unwrap().start(
        id(),
        State::new(),
        RunLimits {
            event_capacity: NonZeroUsize::MIN,
            steps: 3,
            ..Default::default()
        },
    );
    let end = run.wait().await;
    assert_eq!(end.status, RunStatus::Failed(RunError::StepLimit));
    assert_eq!(observer.recv().await, Err(Lagged(3)));
    let snap = observer.resync();
    assert_eq!(snap.sequence, 4);
    assert_eq!(snap.step, 3);
    assert_eq!(snap.state["value"], "!!!");
    assert_eq!(snap.status, end.status);
    assert!(observer.recv().await.unwrap().is_none());
    println!(
        "Lagged by 3 events, resynced sequence {}, committed {:?}",
        snap.sequence, snap.state
    );
}

#[tokio::test]
async fn reducer_panic_terminates_run_at_previous_revision() {
    let mut builder = GraphBuilder::new("rev", "schema");
    builder
        .reducer("sum", |_, _| panic!("host reducer failed"))
        .unwrap();
    builder
        .node("add", [], |_| async { Ok(write("sum", "change", &[])) })
        .unwrap();
    let initial = State::from([("sum".into(), "initial".into())]);
    let (run, mut observer) =
        builder
            .compile("add")
            .unwrap()
            .start(id(), initial, Default::default());
    let end = run.wait().await;
    assert_eq!(
        end.status,
        RunStatus::Failed(RunError::ReducerPanicked("sum".into()))
    );
    assert_eq!(end.state["sum"], "initial");
    assert_eq!(end.step, 0);
    assert_eq!(
        observer.recv().await.unwrap().unwrap().kind,
        EventKind::Terminal(end.status)
    );
    assert!(observer.recv().await.unwrap().is_none());
}
