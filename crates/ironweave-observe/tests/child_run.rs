use ironweave_observe::{Collector, Kind};
use ironweave_runtime::{GraphBuilder, NodeOutput, RunIdentity, RunLimits, State};
use serde_json::json;
use std::num::NonZeroUsize;

#[tokio::test]
async fn detached_child_threads_keep_the_parent_trace_and_select_only_allowed_payloads() {
    let capacity = NonZeroUsize::new(8).unwrap();
    let mut parent = None;
    let mut traces = vec![];
    for (thread, run, parent_id) in [
        ("main", "root", None),
        ("support", "child", Some("root")),
        ("lookup", "grandchild", Some("child")),
    ] {
        let id = RunIdentity {
            run: run.into(),
            thread: thread.into(),
            parent: parent_id.map(String::from),
        };
        let mut collector = Collector::new("orders", capacity, vec![])
            .with_payload_policy(|event| event.get("count").cloned());
        if let Some(parent) = parent.take() {
            collector = collector.with_parent(parent);
        }
        parent = Some(collector.run_context(&id));
        let (send, recv) = collector.channel(capacity);
        let mut graph = GraphBuilder::<()>::new("apply", "1");
        graph.diagnostics(send);
        graph
            .node("count", [], |node| async move {
                node.progress
                    .emit(json!({"count":3,"password":"discard-me"}));
                Ok(NodeOutput::route([]))
            })
            .unwrap();
        let (run, _) =
            graph
                .compile("count")
                .unwrap()
                .start(id, State::default(), RunLimits::default());
        tokio::join!(run.wait(), collector.collect(recv));
        let root = collector
            .spans()
            .iter()
            .find(|s| s.kind == Kind::Run)
            .unwrap();
        traces.push(root.clone());
        let progress = collector
            .spans()
            .iter()
            .find(|s| s.kind == Kind::Progress)
            .unwrap();
        assert_eq!(progress.payload, Some(json!(3)));
    }
    for pair in traces.windows(2) {
        assert_eq!(pair[0].trace_id, pair[1].trace_id);
        assert_eq!(Some(&pair[0].span_id), pair[1].parent_span_id.as_ref());
    }
}
