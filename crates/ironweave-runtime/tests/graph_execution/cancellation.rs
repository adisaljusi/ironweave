use super::{arrival, id};
use ironweave_runtime::*;
use std::num::NonZeroUsize;
use tokio::sync::mpsc;

pub(super) async fn stop_during_fanout() {
    for deadline in [false, true] {
        let mut graph = GraphBuilder::<String>::new("live", "schema");
        let (started, mut arrivals) = mpsc::unbounded_channel();
        let (ended, mut terminations) = mpsc::unbounded_channel();
        struct OnDrop(&'static str, mpsc::UnboundedSender<&'static str>);
        impl Drop for OnDrop {
            fn drop(&mut self) {
                self.1.send(self.0).unwrap();
            }
        }
        graph
            .node("fork", ["a", "b", "queued"], |_| async {
                Ok(NodeOutput::route(["a", "b", "queued"]))
            })
            .unwrap();
        for name in ["a", "b", "queued"] {
            let (started, ended) = (started.clone(), ended.clone());
            graph
                .node(name, [], move |_| {
                    let (started, ended) = (started.clone(), ended.clone());
                    async move {
                        let _guard = OnDrop(name, ended);
                        started.send(name).unwrap();
                        std::future::pending().await
                    }
                })
                .unwrap();
        }
        let duration = std::time::Duration::from_secs(5);
        let limits = RunLimits {
            concurrency: NonZeroUsize::new(2).unwrap(),
            deadline: deadline.then(|| tokio::time::Instant::now() + duration),
            ..Default::default()
        };
        let (run, mut events) = graph
            .compile("fork")
            .unwrap()
            .start(id(), State::new(), limits);
        let mut active = [arrival(&mut arrivals).await, arrival(&mut arrivals).await];
        active.sort();
        assert_eq!(active, ["a", "b"]);
        if deadline {
            tokio::time::advance(duration).await;
        } else {
            run.cancel();
        }
        let end = run.wait().await;
        let mut drained = [
            terminations.try_recv().unwrap(),
            terminations.try_recv().unwrap(),
        ];
        drained.sort();
        assert_eq!(drained, ["a", "b"]);
        assert!(arrivals.try_recv().is_err());
        let reason = if deadline {
            RunError::Deadline
        } else {
            RunError::Cancelled
        };
        assert_eq!(end.status, RunStatus::Failed(reason));
        assert_eq!(
            events.recv().await.unwrap().unwrap().kind,
            EventKind::Committed
        );
        assert_eq!(
            events.recv().await.unwrap().unwrap().kind,
            EventKind::Terminal(end.status.clone())
        );
        assert!(events.recv().await.unwrap().is_none());
        println!(
            "Stopped {:?} at step {}, drained {:?}",
            end.status, end.step, drained
        );
    }
}
