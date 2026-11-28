use ironweave_runtime::*;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Notify;

fn identity() -> ThreadKey {
    ThreadKey::new("tenant", "thread")
}
fn initial() -> Checkpoint {
    Checkpoint::new_input(
        identity(),
        "first",
        GraphVersion::new("g", "s"),
        vec!["loop".into()],
    )
}

#[tokio::test]
async fn obsolete_handle_cannot_cancel_another_run() {
    let store = Arc::new(MemoryCheckpoints::default());
    let cp = initial();
    store.compare_and_swap(&identity(), 0, &cp).await.unwrap();
    let mut graph = GraphBuilder::<Value>::new("g", "s");
    graph.node("loop", [], |_| std::future::pending()).unwrap();
    let graph = graph.compile("loop").unwrap();
    let (obsolete, _) = graph
        .resume_checkpoint(store.clone(), identity(), RunLimits::default())
        .await
        .unwrap();
    let mut replacement = cp.advance().unwrap();
    replacement.run = "second".into();
    store
        .compare_and_swap(&identity(), cp.revision, &replacement)
        .await
        .unwrap();
    assert!(matches!(
        obsolete.cancel().await,
        Err(RecoveryError::Conflict)
    ));
    assert_eq!(store.load(&identity()).await.unwrap(), replacement);
}

#[tokio::test]
async fn stale_loop_snapshot_cannot_replace_committed_state() {
    let store = Arc::new(MemoryCheckpoints::default());
    store
        .compare_and_swap(&identity(), 0, &initial())
        .await
        .unwrap();
    let release = Arc::new(Notify::new());
    let gate = release.clone();
    let mut slow = GraphBuilder::<Value>::new("g", "s");
    slow.node("loop", [], move |_| {
        let gate = gate.clone();
        async move {
            gate.notified().await;
            let mut output = NodeOutput::route([]);
            output.writes.insert("winner".into(), json!("stale"));
            Ok(output)
        }
    })
    .unwrap();
    let (stale, _) = slow
        .compile("loop")
        .unwrap()
        .resume_checkpoint(store.clone(), identity(), RunLimits::default())
        .await
        .unwrap();
    let mut fast = GraphBuilder::<Value>::new("g", "s");
    fast.node("loop", ["loop"], |ctx| async move {
        if ctx.step > 1 {
            std::future::pending::<()>().await;
        }
        let mut out = NodeOutput::route(["loop"]);
        out.writes.insert("winner".into(), json!("fresh"));
        Ok(out)
    })
    .unwrap();
    let (winner, mut observer) = fast
        .compile("loop")
        .unwrap()
        .resume_checkpoint(store.clone(), identity(), RunLimits::default())
        .await
        .unwrap();
    assert_eq!(
        observer.recv().await.unwrap().unwrap().kind,
        EventKind::Committed
    );
    release.notify_one();
    assert!(matches!(stale.wait().await.status, RunStatus::Failed(_)));
    assert_eq!(
        store.load(&identity()).await.unwrap().state["winner"],
        json!("fresh")
    );
    winner.cancel().await.unwrap();
}

struct HeldUnkeyed {
    accepted: Notify,
    release: Notify,
}
impl EffectReceiver for HeldUnkeyed {
    fn keyed(&self) -> bool {
        false
    }
    async fn dispatch(&self, _: &Intent) -> StoreResult<ReceiverReply> {
        self.accepted.notify_one();
        self.release.notified().await;
        Ok(ReceiverReply::Accepted(json!("accepted")))
    }
    async fn receipt(&self, _: &str) -> StoreResult<Option<Value>> {
        panic!("unkeyed receiver has no receipt lookup")
    }
}

#[tokio::test]
async fn late_receiver_reply_resolves_concurrent_uncertainty() {
    let store = Arc::new(MemoryCheckpoints::default());
    let cp = initial();
    store.compare_and_swap(&identity(), 0, &cp).await.unwrap();
    let call = ProposedCall {
        id: "change".into(),
        tool: "order".into(),
        arguments: json!({}),
        provider_call_id: None,
        resource_version: Some(1),
    };
    let review = cp.request_review("review", call).unwrap();
    store
        .compare_and_swap(&identity(), 1, &review)
        .await
        .unwrap();
    let approved = review
        .decide(review.interrupt.as_ref().unwrap(), Decision::Approve, |v| {
            Ok(v.clone())
        })
        .unwrap();
    store
        .compare_and_swap(&identity(), 2, &approved)
        .await
        .unwrap();
    let receiver = Arc::new(HeldUnkeyed {
        accepted: Notify::new(),
        release: Notify::new(),
    });
    let worker = tokio::spawn({
        let store = store.clone();
        let receiver = receiver.clone();
        let graph = cp.graph.clone();
        async move {
            drive_effect(
                store.as_ref(),
                &identity(),
                &graph,
                "change",
                receiver.as_ref(),
            )
            .await
        }
    });
    receiver.accepted.notified().await;
    let uncertain = drive_effect(
        store.as_ref(),
        &identity(),
        &cp.graph,
        "change",
        receiver.as_ref(),
    )
    .await
    .unwrap();
    assert!(matches!(uncertain.effects["change"], Effect::Reconcile(_)));
    receiver.release.notify_one();
    worker.await.unwrap().unwrap();
    assert_eq!(
        store.load(&identity()).await.unwrap().completed["change"],
        json!("accepted")
    );
}

#[tokio::test]
async fn review_cannot_authorize_another_thread_or_tenant() -> StoreResult<()> {
    let store = MemoryCheckpoints::default();
    let home = ThreadKey::new("shop", "support");
    let call = ProposedCall {
        id: "same-call".into(),
        tool: "change".into(),
        arguments: json!({"note":"same"}),
        provider_call_id: None,
        resource_version: Some(1),
    };
    let mut reviews = Vec::new();
    for key in [
        home.clone(),
        ThreadKey::new("shop", "other"),
        ThreadKey::new("competitor", "support"),
    ] {
        let first = Checkpoint::new_input(
            key.clone(),
            "same-run",
            GraphVersion::new("g", "s"),
            vec!["review".into()],
        );
        store.compare_and_swap(&key, 0, &first).await?;
        let next = first.request_review("same-interrupt", call.clone())?;
        store.compare_and_swap(&key, first.revision, &next).await?;
        reviews.push(store.load(&key).await?);
    }
    let authorized = reviews[0].interrupt.as_ref().unwrap();
    for foreign in &reviews[1..] {
        let foreign_review = foreign.interrupt.as_ref().unwrap();
        assert!(matches!(
            store
                .compare_and_swap(&foreign.owner, foreign.revision, &reviews[0].advance()?)
                .await,
            Err(RecoveryError::Conflict)
        ));
        assert_eq!(foreign_review.revision, authorized.revision);
        assert_eq!(foreign_review.run, authorized.run);
        assert_eq!(foreign_review.interrupt, authorized.interrupt);
        assert_eq!(foreign_review.call, authorized.call);
        assert!(matches!(
            foreign.decide(authorized, Decision::Approve, |v| Ok(v.clone())),
            Err(RecoveryError::Conflict)
        ));
    }
    let approved = reviews[0].decide(authorized, Decision::Approve, |v| Ok(v.clone()))?;
    store
        .compare_and_swap(&home, reviews[0].revision, &approved)
        .await?;
    assert!(matches!(
        store.load(&home).await?.effects["same-call"],
        Effect::Ready(_)
    ));
    Ok(())
}
