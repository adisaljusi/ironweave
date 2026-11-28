#[path = "leased_runs/fixture.rs"]
mod fixture;
#[path = "leased_runs/live_ring.rs"]
mod live_ring;
#[path = "leased_runs/worker.rs"]
mod worker;
use fixture::{Fixture, barrier};
use ironweave_postgres::RunStatus;
use ironweave_runtime::*;
use ironweave_testkit::storage_contract::{namespaced_values, stale_checkpoint};
use order_support::recovery::{CALL, OrderReceiver, graph_version, thread, validate};
use serde_json::json;
use std::{sync::Arc, time::Duration};

#[tokio::test]
#[ignore = "worker process entry point spawned by the two leased-run tests"]
async fn process_worker() {
    worker::worker().await
}

#[tokio::test]
async fn storage_contract() {
    Fixture::scenario(async |f| {
        namespaced_values(Arc::new(f.store.clone())).await;
        stale_checkpoint(&f.store, Arc::new(f.store.clone())).await;
    })
    .await;
}

fn input(run: &str) -> Checkpoint {
    Checkpoint::new_input(thread(), run, graph_version(), vec![])
}

async fn crash(keyed: bool) {
    Fixture::scenario(async |f| {
        let db = &f.store;
        db.submit(&input("support-1"), None).await.unwrap();
        let mut holder = f.child("hold", keyed);
        barrier(f.dir.path(), "dispatched").await;
        assert!(matches!(
            db.load(&thread()).await.unwrap().effects[CALL],
            Effect::Dispatched(_)
        ));
        let receiver = OrderReceiver::open(f.dir.path().join("receiver.db"), keyed)
            .await
            .unwrap();
        assert_eq!(receiver.audit().await.unwrap().mutations, 1);
        assert!(
            db.claim("early", Duration::from_secs(60))
                .await
                .unwrap()
                .is_none()
        );
        holder.kill();
        f.expire().await;
        f.child("recover", keyed).finish().await;
        let cp = db.load(&thread()).await.unwrap();
        let run = db.run("reference", "support-1").await.unwrap();
        let ledger = receiver.audit().await.unwrap();
        let events = db.events("reference", "support-1", 0).await.unwrap();
        println!(
            "recovered status {:?}, epoch {}, ledger {ledger:?}",
            run.status, run.epoch
        );
        assert_eq!(ledger.mutations, 1);
        assert_eq!(run.epoch, 2);
        if keyed {
            assert_eq!(run.status, RunStatus::Completed);
            let Effect::Receipt { intent, result } = &cp.effects[CALL] else {
                panic!("missing receipt")
            };
            assert_eq!(result, &json!({"version":2}));
            assert_eq!(
                ledger.keys,
                [
                    Some(intent.operation_key.clone()),
                    Some(intent.operation_key.clone())
                ]
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|e| e.payload["kind"] == "completed")
                    .count(),
                1
            );
            let turn = cp.new_turn("support-2", vec![]).unwrap();
            let mut forged = turn.clone();
            forged.effects = cp.effects.clone();
            assert!(matches!(
                db.submit(&forged, None).await,
                Err(RecoveryError::Conflict)
            ));
            let second = db.submit(&turn, None).await.unwrap();
            assert_eq!(
                db.events("reference", "support-2", 0).await.unwrap()[0].cursor,
                1
            );
            assert_eq!(second.revision, run.revision + 1);
            assert_eq!(db.runs(&thread()).await.unwrap().len(), 2);
            assert_eq!(db.load_revision(&thread(), cp.revision).await.unwrap(), cp);
        } else {
            assert_eq!(run.status, RunStatus::Paused);
            assert!(matches!(cp.effects[CALL], Effect::Reconcile(_)));
            assert_eq!(ledger.keys, [None]);
        }
        assert!(
            db.events("reference", "support-1", events.last().unwrap().cursor)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            db.run("other", "support-1").await,
            Err(RecoveryError::Missing)
        ));
    })
    .await;
}

#[tokio::test]
async fn worker_takeover() {
    crash(true).await
}

#[tokio::test]
async fn stale_fence() {
    Fixture::scenario(async |f| {
        let db = &f.store;
        let first = input("support-1");
        let candidate = input("retry-id");
        let (one, two) =
            tokio::join!(biased; db.submit(&first,Some("req")), db.submit(&candidate,Some("req")));
        let one = one.unwrap();
        assert_eq!(one.run, two.unwrap().run);
        assert_eq!(db.runs(&thread()).await.unwrap().len(), 1);
        let mut changed = input("other");
        changed.state.insert("amount".into(), json!(5));
        assert!(matches!(
            db.submit(&changed, Some("req")).await,
            Err(RecoveryError::Conflict)
        ));
        let mut separate = input("support-1");
        separate.owner = ThreadKey::new("other", "different");
        assert_eq!(
            db.submit(&separate, Some("req")).await.unwrap().tenant,
            "other"
        );
        assert_eq!(db.threads("reference").await.unwrap(), ["support"]);
        assert_eq!(db.threads("other").await.unwrap(), ["different"]);
        let head = db.load(&thread()).await.unwrap();
        let overlap = head.new_turn("overlap", vec![]).unwrap();
        assert!(matches!(
            db.submit(&overlap, None).await,
            Err(RecoveryError::Conflict)
        ));
        assert_eq!(db.load(&thread()).await.unwrap(), head);
        // Processes target a known ID, independent of which submission won.
    })
    .await;
    Fixture::scenario(async |f| {
        let db = &f.store;
        db.submit(&input("support-1"), None).await.unwrap();
        let holder = f.child("stale", true);
        barrier(f.dir.path(), "pending").await;
        let old = db.run("reference", "support-1").await.unwrap();
        f.expire().await;
        let replacement = db
            .claim("replacement", Duration::from_secs(60))
            .await
            .unwrap()
            .unwrap();
        let cp = replacement.load(&thread()).await.unwrap();
        assert_eq!(replacement.epoch(), old.epoch + 1);
        let review = cp.interrupt.as_ref().unwrap();
        assert!(matches!(
            db.decide(&old, review, Decision::Approve, validate).await,
            Err(RecoveryError::Conflict)
        ));
        assert!(matches!(
            db.compare_and_swap(&thread(), cp.revision, &cp.advance().unwrap())
                .await,
            Err(RecoveryError::Conflict)
        ));
        std::fs::write(f.dir.path().join("release"), "takeover").unwrap();
        holder.finish().await;
        assert_eq!(replacement.load(&thread()).await.unwrap(), cp);
        let current = db.run("reference", "support-1").await.unwrap();
        assert_eq!(current.status, RunStatus::Running);
        assert!(
            db.events("reference", "support-1", 0)
                .await
                .unwrap()
                .iter()
                .all(|e| e.payload["kind"] != "stale")
        );
        db.decide(&current, review, Decision::Approve, validate)
            .await
            .unwrap();
        assert!(matches!(
            replacement.load(&thread()).await,
            Err(RecoveryError::Conflict)
        ));
        let current = db.run("reference", "support-1").await.unwrap();
        db.cancel(&current).await.unwrap();
        let lease = db
            .claim("stop", Duration::from_secs(60))
            .await
            .unwrap()
            .unwrap();
        let cp = lease.load(&thread()).await.unwrap();
        assert!(cp.cancelled);
        lease
            .finish(cp.revision, RunStatus::Cancelled)
            .await
            .unwrap();
    })
    .await;
    crash(false).await
}

#[tokio::test]
async fn explicit_retry_requeues_only_a_parked_keyed_delivery() {
    for mode in ["keyed", "unkeyed", "review"] {
        Fixture::scenario(async |f| {
            let cp = input(mode);
            let db = &f.store;
            db.submit(&cp, None).await.unwrap();
            let lease = db
                .claim("first", Duration::from_secs(10))
                .await
                .unwrap()
                .unwrap();
            let call = ProposedCall {
                id: "call".into(),
                tool: "write".into(),
                provider_call_id: None,
                arguments: json!({"value":1}),
                resource_version: None,
            };
            let next = if mode == "review" {
                cp.request_review("review", call).unwrap()
            } else {
                let mut next = cp.advance().unwrap();
                next.next = vec!["tools".into()];
                next.effects.insert(
                    call.id.clone(),
                    Effect::Dispatched(Intent {
                        operation_key: "same-operation".into(),
                        call,
                        keyed: mode == "keyed",
                    }),
                );
                next
            };
            lease
                .compare_and_swap(&cp.owner, cp.revision, &next)
                .await
                .unwrap();
            lease
                .finish(next.revision, RunStatus::Paused)
                .await
                .unwrap();
            let parked = db.run(&cp.owner.tenant, mode).await.unwrap();
            assert!(
                db.claim("automatic", Duration::from_secs(10))
                    .await
                    .unwrap()
                    .is_none()
            );
            let retried = db.retry_delivery(&parked).await;
            if mode == "keyed" {
                retried.unwrap();
                assert!(matches!(
                    db.retry_delivery(&parked).await,
                    Err(RecoveryError::Conflict)
                ));
                let replacement = db
                    .claim("replacement", Duration::from_secs(10))
                    .await
                    .unwrap()
                    .unwrap();
                let restored = replacement.load(&cp.owner).await.unwrap();
                assert_eq!(restored.effects, next.effects);
                assert_eq!(restored.next, next.next);
                assert!(replacement.epoch() > lease.epoch());
            } else {
                assert!(matches!(retried, Err(RecoveryError::Conflict)));
                assert_eq!(db.run(&cp.owner.tenant, mode).await.unwrap(), parked);
            }
        })
        .await;
    }
}
