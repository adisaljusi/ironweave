use super::fixture::*;
use ironweave_postgres::{PgStore, RunStatus};
use ironweave_runtime::*;
use order_support::recovery::{CALL, OrderReceiver, graph_version, thread, validate};
use serde_json::{Value, json};
use std::{env, path::PathBuf, time::Duration};

struct Hold {
    receiver: OrderReceiver,
    dir: PathBuf,
}
impl EffectReceiver for Hold {
    fn keyed(&self) -> bool {
        self.receiver.keyed()
    }
    async fn dispatch(&self, intent: &Intent) -> StoreResult<ReceiverReply> {
        let reply = self.receiver.dispatch(intent).await?;
        std::fs::write(self.dir.join("dispatched"), "committed").unwrap();
        barrier(&self.dir, "release").await;
        Ok(reply)
    }
    async fn receipt(&self, key: &str) -> StoreResult<Option<Value>> {
        self.receiver.receipt(key).await
    }
}

pub async fn worker() {
    let db = PgStore::from_pool(schema_pool(&env::var("IW_TEST_SCHEMA").unwrap()).await)
        .await
        .unwrap();
    let mode = env::var("IW_TEST_MODE").unwrap();
    let dir = directory();
    let keyed = env::var("IW_TEST_KEYED").unwrap() == "true";
    let receiver = OrderReceiver::open(dir.join("receiver.db"), keyed)
        .await
        .unwrap();
    let lease = db
        .claim(&mode, Duration::from_secs(300))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lease.run_id(), "support-1");
    let cp = lease.load(&thread()).await.unwrap();
    println!(
        "worker {mode} epoch {} revision {}",
        lease.epoch(),
        cp.revision
    );
    match mode.as_str() {
        "hold" | "stale" => {
            let review = cp
                .request_review(
                    "review",
                    ProposedCall {
                        id: CALL.into(),
                        tool: "change_delivery_note".into(),
                        arguments: json!({"order":"A-104","note":"parcel desk"}),
                        provider_call_id: None,
                        resource_version: Some(1),
                    },
                )
                .unwrap();
            lease
                .compare_and_swap(&thread(), cp.revision, &review)
                .await
                .unwrap();
            let approved = review
                .decide(
                    review.interrupt.as_ref().unwrap(),
                    Decision::Approve,
                    validate,
                )
                .unwrap();
            if mode == "stale" {
                std::fs::write(dir.join("pending"), "review").unwrap();
                barrier(&dir, "release").await;
                let revision = review.revision;
                for result in [
                    lease
                        .compare_and_swap(&thread(), revision, &review.advance().unwrap())
                        .await,
                    lease.compare_and_swap(&thread(), revision, &approved).await,
                    lease.record_event(revision, json!({"kind":"stale"})).await,
                    lease.finish(revision, RunStatus::Failed).await,
                    lease.renew(revision, Duration::from_secs(60)).await,
                ] {
                    assert!(matches!(result, Err(RecoveryError::Conflict)));
                }
                println!(
                    "stale worker checkpoint, approval, event, terminal and renewal rejected at revision {revision}"
                );
            } else {
                lease
                    .compare_and_swap(&thread(), review.revision, &approved)
                    .await
                    .unwrap();
                drive_effect(
                    &lease,
                    &thread(),
                    &graph_version(),
                    CALL,
                    &Hold { receiver, dir },
                )
                .await
                .unwrap();
                panic!("worker should be killed after receiver commits")
            }
        }
        "recover" => {
            let row = drive_effect(&lease, &thread(), &graph_version(), CALL, &receiver)
                .await
                .unwrap();
            if keyed {
                assert!(matches!(row.effects[CALL], Effect::Receipt { .. }));
                lease.complete(row.revision).await.unwrap();
                lease.complete(row.revision).await.unwrap();
            } else {
                assert!(matches!(row.effects[CALL], Effect::Reconcile(_)));
                assert!(matches!(
                    lease.complete(row.revision).await,
                    Err(RecoveryError::Conflict)
                ));
                lease.finish(row.revision, RunStatus::Paused).await.unwrap();
            }
        }
        _ => panic!("unknown worker mode"),
    }
}
