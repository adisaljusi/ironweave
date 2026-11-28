use ironweave_runtime::*;
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};
use tokio::sync::Notify;

#[derive(Default)]
struct GatedCommit {
    gate_step: u64,
    store: MemoryCheckpoints,
    entered: Notify,
    release: Notify,
}
impl CheckpointStore for GatedCommit {
    async fn load(&self, key: &ThreadKey) -> StoreResult<Checkpoint> {
        self.store.load(key).await
    }
    async fn load_revision(&self, key: &ThreadKey, revision: u64) -> StoreResult<Checkpoint> {
        self.store.load_revision(key, revision).await
    }
    async fn compare_and_swap(
        &self,
        key: &ThreadKey,
        revision: u64,
        next: &Checkpoint,
    ) -> StoreResult<()> {
        if next.step == self.gate_step && revision == 1 && !next.cancelled {
            self.entered.notify_one();
            self.release.notified().await;
        }
        self.store.compare_and_swap(key, revision, next).await
    }
}

fn initial() -> (Checkpoint, AgentAllowance) {
    let grants = AgentAllowance {
        tools: BTreeSet::new(),
        model_budget: 1,
        tool_budget: 0,
        model_calls: 0,
        tool_calls: 0,
    };
    let mut cp = Checkpoint::new_input(
        ThreadKey::new("tenant", "thread"),
        "run",
        GraphVersion::new("agent", "1"),
        vec!["model".into()],
    );
    cp.bookkeeping = Some(AgentBookkeeping::V1(grants.clone()));
    (cp, grants)
}

#[tokio::test]
async fn commit_preserves_a_racing_model_charge() -> Result<(), Box<dyn std::error::Error>> {
    let store = Arc::new(GatedCommit {
        gate_step: 1,
        ..Default::default()
    });
    let (cp, grants) = initial();
    let key = cp.owner.clone();
    store.compare_and_swap(&key, 0, &cp).await?;
    let mut builder = GraphBuilder::<Value>::new("agent", "1");
    builder
        .node("model", [], |_| async {
            let mut out = NodeOutput::route([]);
            out.writes.insert("answer".into(), json!("complete"));
            Ok(out)
        })
        .unwrap();
    let (run, _) = builder
        .compile("model")
        .unwrap()
        .resume_checkpoint_at(store.clone(), key.clone(), RunLimits::default(), &cp)
        .await?;
    store.entered.notified().await;
    reserve_attempt(
        store.as_ref(),
        &key,
        &cp.run,
        &cp.graph,
        1,
        &grants,
        Reservation::Model,
    )
    .await?;
    store.release.notify_one();

    assert_eq!(run.wait().await.status, RunStatus::Succeeded);
    let committed = store.load(&key).await?;
    assert_eq!(committed.state["answer"], "complete");
    let Some(AgentBookkeeping::V1(charges)) = committed.bookkeeping else {
        panic!("missing charges")
    };
    assert_eq!(charges.model_calls, 1);
    assert_eq!(committed.step, 1);
    Ok(())
}

#[tokio::test]
async fn cancellation_fences_a_racing_model_reservation() -> StoreResult<()> {
    let store = GatedCommit::default();
    let (cp, grants) = initial();
    store.compare_and_swap(&cp.owner, 0, &cp).await?;
    let reserve = reserve_attempt(
        &store,
        &cp.owner,
        &cp.run,
        &cp.graph,
        1,
        &grants,
        Reservation::Model,
    );
    let cancel = async {
        store.entered.notified().await;
        let result = cancel_checkpoint(&store, &cp.owner, &cp.run, &cp.graph).await;
        store.release.notify_one();
        result
    };
    let (reservation, cancelled) = tokio::join!(reserve, cancel);
    assert!(matches!(
        reservation,
        Err(ReservationError::Recovery(RecoveryError::Conflict))
    ));
    let saved = store.load(&cp.owner).await?;
    assert_eq!(saved, cancelled?);
    assert_eq!(saved.bookkeeping, cp.bookkeeping);
    Ok(())
}
