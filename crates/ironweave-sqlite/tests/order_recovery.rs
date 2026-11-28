#[path = "order_recovery/process.rs"]
mod process;
use ironweave_runtime::*;
use ironweave_sqlite::SqliteCheckpoints;
use order_support::recovery::*;
use process::{child, fixture, interrupt_process};
use serde_json::{Value, json};
use std::{error::Error, sync::Arc};

type BoxError = Box<dyn Error>;
#[tokio::test]
#[ignore = "child process entry point for the crash/restart scenarios"]
async fn process_worker() -> Result<(), BoxError> {
    process::worker().await
}

#[tokio::test]
async fn resume_after_kill() -> Result<(), BoxError> {
    let dir = tempfile::tempdir()?;
    interrupt_process(dir.path(), true, "kill").await?;
    assert!(child(dir.path(), true, "recover")?.wait()?.success());
    let (store, orders) = fixture(dir.path(), true).await?;
    let cp = store.load(&thread()).await?;
    let ledger = orders.audit().await?;
    println!("keyed crash and restart ledger {ledger:?}");
    assert_eq!(
        (ledger.mutations, ledger.followups, ledger.reads),
        (1, 1, 1)
    );
    assert_eq!(ledger.notes, ["hand to concierge"]);
    assert_eq!(ledger.keys.len(), 2);
    let Effect::Receipt { intent, result } = &cp.effects[CALL] else {
        panic!("missing receipt");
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
        cp.completed["lookup-1"],
        json!({"id":"A-104","status":"processing","version":1})
    );

    let next_turn = cp.new_turn("another-invocation", vec!["lookup".into()])?;
    assert_eq!(next_turn.state, cp.state);
    assert!(next_turn.effects.is_empty());
    store
        .compare_and_swap(&thread(), cp.revision, &next_turn)
        .await?;
    assert_eq!(store.load_revision(&thread(), cp.revision).await?, cp);

    let before_change = store
        .load_revision(
            &thread(),
            intent_key_review_revision(store.as_ref(), cp.revision).await?,
        )
        .await?;
    let fork_key = ThreadKey::new("replay-tenant", "support");
    let replay = before_change.fork(fork_key.clone(), "forked-run", vec!["review".into()])?;
    store.compare_and_swap(&fork_key, 0, &replay).await?;
    let graph = workflow(store.clone(), orders.clone(), Arc::new(orders.clone()))?;
    let (run, _) = graph
        .resume_checkpoint(store.clone(), fork_key.clone(), RunLimits::default())
        .await?;
    assert_eq!(run.wait().await.status, RunStatus::Succeeded);
    let forked = store.load(&fork_key).await?;
    assert!(forked.interrupt.is_some() && forked.effects.is_empty());
    assert!(matches!(
        forked.decide(
            before_change.interrupt.as_ref().unwrap(),
            Decision::Approve,
            validate
        ),
        Err(RecoveryError::Conflict)
    ));
    assert_eq!(orders.audit().await?.mutations, 1);

    let memory = MemoryCheckpoints::default();
    let original = cp.fork(thread(), "manual", vec!["review".into()])?;
    assert!(
        original.interrupt.is_none()
            && original.effects.is_empty()
            && !original.completed.contains_key(CALL)
    );
    memory.compare_and_swap(&thread(), 0, &original).await?;
    for (name, decision, expected) in [
        (
            "reject",
            Decision::Reject("declined".into()),
            json!({"rejected":"declined"}),
        ),
        (
            "answer",
            Decision::Answer(json!("answered")),
            json!("answered"),
        ),
        (
            "external",
            Decision::ExternalResult(json!({"external":true})),
            json!({"external":true}),
        ),
    ] {
        let prior = memory.load(&thread()).await?;
        let call = ProposedCall {
            id: name.into(),
            tool: "external".into(),
            arguments: json!({}),
            provider_call_id: None,
            resource_version: Some(1),
        };
        let pending = prior.request_review(format!("review-{name}"), call)?;
        memory
            .compare_and_swap(&thread(), prior.revision, &pending)
            .await?;
        let done = pending.decide(pending.interrupt.as_ref().unwrap(), decision, |v| {
            Ok(v.clone())
        })?;
        memory
            .compare_and_swap(&thread(), pending.revision, &done)
            .await?;
        assert_eq!(memory.load(&thread()).await?.completed[name], expected);
    }
    Ok(())
}

async fn intent_key_review_revision(
    store: &SqliteCheckpoints,
    latest: u64,
) -> Result<u64, BoxError> {
    for revision in (1..latest).rev() {
        let historical = store.load_revision(&thread(), revision).await?;
        if historical.interrupt.is_some() {
            return Ok(revision);
        }
    }
    Err("no historical review".into())
}

#[tokio::test]
async fn uncertain_effect() -> Result<(), BoxError> {
    for (keyed, mode) in [(false, "kill"), (true, "cancel"), (false, "cancel")] {
        let dir = tempfile::tempdir()?;
        interrupt_process(dir.path(), keyed, mode).await?;
        let (store, orders) = fixture(dir.path(), keyed).await?;
        let intent = match &store.load(&thread()).await?.effects[CALL] {
            Effect::Dispatched(i) => i.clone(),
            e => panic!("unexpected: {e:?}"),
        };
        for restart in 1..=2 {
            assert!(child(dir.path(), keyed, "recover")?.wait()?.success());
            let cp = store.load(&thread()).await?;
            let ledger = orders.audit().await?;
            println!(
                "{mode}, keyed={keyed}, restart {restart}: {ledger:?}, outcome {:?}",
                cp.effects[CALL]
            );
            assert_eq!(
                (
                    ledger.mutations,
                    ledger.followups,
                    ledger.reads,
                    ledger.keys.len()
                ),
                (1, 0, 1, 1)
            );
            assert_eq!(cp.cancelled, mode == "cancel");
            if keyed {
                assert_eq!(ledger.keys, [Some(intent.operation_key.clone())]);
                assert_eq!(
                    cp.effects[CALL],
                    Effect::Receipt {
                        intent: intent.clone(),
                        result: json!({"version":2})
                    }
                );
            } else {
                assert_eq!(ledger.keys, [None]);
                assert_eq!(cp.effects[CALL], Effect::Reconcile(intent.clone()));
            }
        }
    }
    invalid_decisions().await?;
    Ok(())
}

async fn invalid_decisions() -> Result<(), BoxError> {
    let dir = tempfile::tempdir()?;
    process::prepare(dir.path(), true).await?;
    let (store, orders) = fixture(dir.path(), true).await?;
    let cp = store.load(&thread()).await?;
    let pending = store.load_revision(&thread(), cp.revision - 1).await?;
    let reviewed = pending.interrupt.as_ref().unwrap();
    assert!(matches!(
        cp.decide(reviewed, Decision::Approve, validate),
        Err(RecoveryError::Conflict)
    ));
    assert!(matches!(
        pending.decide(reviewed, Decision::Edit(json!({"note":"   "})), validate),
        Err(RecoveryError::Invalid(_))
    ));
    let mut other = reviewed.clone();
    other.call.arguments = json!({"order":"A-104","note":"other"});
    assert!(matches!(
        pending.decide(&other, Decision::Approve, validate),
        Err(RecoveryError::Conflict)
    ));
    let mut stale = reviewed.clone();
    stale.revision -= 1;
    assert!(matches!(
        pending.decide(&stale, Decision::Approve, validate),
        Err(RecoveryError::Conflict)
    ));
    assert!(matches!(
        store
            .compare_and_swap(&thread(), pending.revision, &cp)
            .await,
        Err(RecoveryError::Conflict)
    ));
    for incompatible in [
        GraphVersion::new("orders/2", "order-state/1"),
        GraphVersion::new("orders/1", "order-state/2"),
    ] {
        assert!(matches!(
            drive_effect(store.as_ref(), &thread(), &incompatible, CALL, &orders).await,
            Err(RecoveryError::Incompatible)
        ));
    }
    assert!(orders.audit().await?.keys.is_empty());

    let unrelated = Intent {
        operation_key: "another-customer-request".into(),
        call: reviewed.call.clone(),
        keyed: true,
    };
    assert!(matches!(
        orders.dispatch(&unrelated).await?,
        ReceiverReply::Accepted(_)
    ));
    let refresh = drive_effect(store.as_ref(), &thread(), &graph_version(), CALL, &orders).await?;
    let new_review = refresh.interrupt.as_ref().unwrap();
    assert_eq!(new_review.call.resource_version, Some(2));
    assert_eq!(new_review.owner, thread());
    assert_eq!(orders.audit().await?.mutations, 1);
    assert!(matches!(
        refresh.decide(reviewed, Decision::Approve, validate),
        Err(RecoveryError::Conflict)
    ));
    let fresh = refresh.decide(new_review, Decision::Approve, validate)?;
    store
        .compare_and_swap(&thread(), refresh.revision, &fresh)
        .await?;
    drive_effect(store.as_ref(), &thread(), &graph_version(), CALL, &orders).await?;
    assert_eq!(orders.audit().await?.mutations, 2);
    Ok(())
}
