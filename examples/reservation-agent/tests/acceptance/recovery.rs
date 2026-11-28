#[path = "embedded_evidence.rs"]
mod embedded_evidence;
use super::{
    driver::{Host, Result},
    review::{pending, requests, result_commit},
};
use embedded_evidence::capture;
use ironweave_runtime::{Checkpoint, CheckpointStore, Effect, Review};
use ironweave_sqlite::SqliteCheckpoints;
use reservation_agent::{
    receiver::{Ledger, Receiver},
    *,
};
use std::{fs, path::Path};

async fn approved(dir: &Path, scenario: &str) -> Result<(Host, Review)> {
    println!("backend=embedded sqlite checkpoint.db, independent receiver.db");
    let (mut proposer, cp, review) = pending(dir).await?;
    proposer.kill_and_join()?;
    let mut executor = Host::launch(dir, "reopen-review")?;
    executor.gate(&dir.join("reopened")).await?;
    let seen: Review = serde_json::from_slice(&fs::read(dir.join("reopened"))?)?;
    assert_eq!(seen, review);
    let store = SqliteCheckpoints::open(dir.join("checkpoint.db")).await?;
    assert_eq!(store.load(&thread()).await?, cp);
    let ledger = Receiver::open(dir).await?.audit().await?;
    assert!(ledger.attempts.is_empty() && ledger.reservations.is_empty());
    assert_eq!(requests(dir)?.len(), 1);
    capture(dir, scenario, "pending", &cp, &ledger)?;
    println!(
        "reopened identical review revision {}, receiver {ledger:?}",
        review.revision
    );
    let command = dir.join("approval.tmp");
    fs::write(&command, serde_json::to_vec(&review)?)?;
    fs::rename(command, dir.join("approve-review"))?;
    Ok((executor, review))
}

pub async fn recorded() -> Result<()> {
    recorded_at_receipt(false).await?;
    recorded_at_receipt(true).await
}

async fn recorded_at_receipt(sibling: bool) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    fs::write(dir.join("hold-receipt"), [])?;
    fs::write(dir.join("audit-middleware"), [])?;
    if sibling {
        fs::write(dir.join("second-sibling"), [])?;
    }
    let scenario = if sibling {
        "recorded-denied-sibling"
    } else {
        "recorded"
    };
    let (mut active, review) = approved(dir, scenario).await?;
    active.gate(&dir.join("receipt-committed")).await?;
    let store = SqliteCheckpoints::open(dir.join("checkpoint.db")).await?;
    let cp = store.load(&thread()).await?;
    let ledger = Receiver::open(dir).await?.audit().await?;
    let Effect::Receipt { intent, result } = &cp.effects[&review.call.id] else {
        panic!("missing durable receipt")
    };
    assert_eq!(intent.call, review.call);
    assert_eq!(result["output"], ledger.reservations[0].receipt);
    assert_cut(&cp, &review, &ledger, true);
    capture(dir, scenario, "active-crash", &cp, &ledger)?;
    active.kill_and_join()?;
    assert_eq!(cp, store.load(&thread()).await?);
    assert_eq!(ledger, Receiver::open(dir).await?.audit().await?);
    fs::remove_file(dir.join("hold-receipt"))?;
    if sibling {
        fs::write(dir.join("revoke"), [])?;
        Host::launch(dir, "recover-failed")?.finish().await?;
        let failed = store.load(&thread()).await?;
        assert!(fs::read_to_string(dir.join("failure"))?.contains("permission denied"));
        assert_eq!(failed.effects[&review.call.id], cp.effects[&review.call.id]);
        assert!(failed.next.is_empty());
        Host::launch(dir, "recover-failed")?.finish().await?;
        assert_eq!(store.load(&thread()).await?, failed);
        assert_eq!(Receiver::open(dir).await?.audit().await?, ledger);
        assert_eq!(
            fs::read_to_string(dir.join("middleware-calls"))?
                .lines()
                .collect::<Vec<_>>(),
            [CALL]
        );
        assert_eq!(requests(dir)?.len(), 1);
        println!(
            "second sibling denied on replacement, original receipt and one middleware invocation preserved across another reopen"
        );
        capture(dir, scenario, "recovered", &failed, &ledger)?;
        return Ok(());
    }
    Host::launch(dir, "recover")?.finish().await?;
    let end = store.load(&thread()).await?;
    assert_eq!(Receiver::open(dir).await?.audit().await?, ledger);
    assert_eq!(
        fs::read_to_string(dir.join("middleware-calls"))?
            .lines()
            .collect::<Vec<_>>(),
        [CALL]
    );
    super::recovery_result::completed(dir, &end, &review, &ledger)?;
    capture(dir, scenario, "recovered", &end, &ledger)?;
    result_commit(&store, end.revision).await?;
    assert_eq!(requests(dir)?.len(), 2);
    Ok(())
}

pub fn assert_cut(cp: &Checkpoint, review: &Review, ledger: &Ledger, recorded: bool) {
    assert_eq!((ledger.attempts.len(), ledger.reservations.len()), (1, 1));
    let row = &ledger.reservations[0];
    assert_eq!(ledger.attempts[0], row.delivery);
    assert_eq!(
        (row.delivery.sku.as_str(), row.delivery.quantity),
        ("SKU-7", 2)
    );
    let effect = &cp.effects[&review.call.id];
    let intent = match effect {
        Effect::Receipt { intent, result } if recorded => {
            assert_eq!(result["output"], row.receipt);
            intent
        }
        Effect::Dispatched(intent) if !recorded => intent,
        other => panic!("wrong crash boundary {other:?}"),
    };
    assert_eq!(intent.operation_key, row.delivery.key);
    assert_eq!(intent.call, review.call);
    assert_eq!(
        cp.state["messages"].as_array().expect("conversation").len(),
        2
    );
    assert_eq!(cp.state["updates"], serde_json::json!({}));
    println!(
        "before kill revision {} effect {effect:?}; receiver {ledger:?}",
        cp.revision
    );
}

pub async fn keyed() -> Result<()> {
    redeliver(false).await?;
    redeliver(true).await
}
async fn redeliver(live_loss: bool) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    fs::write(dir.join("hold-reply"), [])?;
    let scenario = if live_loss {
        "keyed-live-loss"
    } else {
        "keyed"
    };
    let (mut active, review) = approved(dir, scenario).await?;
    active.gate(&dir.join("receiver-committed")).await?;
    let store = SqliteCheckpoints::open(dir.join("checkpoint.db")).await?;
    let receiver = Receiver::open(dir).await?;
    let crashed = store.load(&thread()).await?;
    let original = receiver.audit().await?;
    capture(dir, scenario, "active-crash", &crashed, &original)?;
    assert_cut(&crashed, &review, &original, false);
    assert_eq!(requests(dir)?.len(), 1);
    if live_loss {
        fs::write(dir.join("drop-reply"), [])?;
        active.finish().await?;
        let retry: ironweave_runtime::Intent =
            serde_json::from_slice(&fs::read(dir.join("retryable.json"))?)?;
        assert_eq!(crashed.effects[&review.call.id], Effect::Dispatched(retry));
    } else {
        active.kill_and_join()?;
    }
    assert_eq!(store.load(&thread()).await?, crashed);
    assert_eq!(receiver.audit().await?, original);
    fs::remove_file(dir.join("hold-reply"))?;
    Host::launch(dir, "recover")?.finish().await?;
    let ledger = receiver.audit().await?;
    assert_eq!(ledger.attempts.len(), 2);
    assert!(
        ledger
            .attempts
            .iter()
            .all(|attempt| attempt == &original.attempts[0])
    );
    assert_eq!(ledger.reservations, original.reservations);
    let end = store.load(&thread()).await?;
    let Effect::Receipt { result, .. } = &end.effects[&review.call.id] else {
        panic!("missing receipt after redelivery")
    };
    assert_eq!(result["output"], ledger.reservations[0].receipt);
    super::recovery_result::completed(dir, &end, &review, &ledger)?;
    capture(dir, scenario, "recovered", &end, &ledger)?;
    result_commit(&store, end.revision).await?;
    assert_eq!(requests(dir)?.len(), 2);
    println!("same-key redelivery recovered original receipt, final ledger {ledger:?}");
    Ok(())
}

pub async fn unknown() -> Result<()> {
    for mode in [
        Interruption::Killed,
        Interruption::LostReply,
        Interruption::ChangedReceiver,
        Interruption::RevokedGrant,
        Interruption::SiblingVersionFails,
        Interruption::SiblingRevoked,
    ] {
        uncertain(mode).await?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Interruption {
    Killed,
    LostReply,
    ChangedReceiver,
    RevokedGrant,
    SiblingVersionFails,
    SiblingRevoked,
}
async fn uncertain(mode: Interruption) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    fs::write(dir.join("hold-reply"), [])?;
    if matches!(
        mode,
        Interruption::SiblingVersionFails | Interruption::SiblingRevoked
    ) {
        fs::write(dir.join("availability-sibling"), [])?;
    }
    if matches!(mode, Interruption::Killed | Interruption::LostReply) {
        fs::write(dir.join("unkeyed"), [])?;
    }
    let scenario = format!("unknown-{mode:?}");
    let (mut active, review) = approved(dir, &scenario).await?;
    active.gate(&dir.join("receiver-committed")).await?;
    let store = SqliteCheckpoints::open(dir.join("checkpoint.db")).await?;
    let receiver = Receiver::open(dir).await?;
    let crashed = store.load(&thread()).await?;
    let original = receiver.audit().await?;
    capture(dir, &scenario, "active-crash", &crashed, &original)?;
    assert_cut(&crashed, &review, &original, false);
    let Effect::Dispatched(intent) = &crashed.effects[&review.call.id] else {
        panic!("no dispatched intent")
    };
    if mode == Interruption::LostReply {
        fs::write(dir.join("drop-reply"), [])?;
        active.finish().await?;
    } else {
        active.kill_and_join()?;
        assert_eq!(store.load(&thread()).await?, crashed);
        assert_eq!(receiver.audit().await?, original);
        fs::remove_file(dir.join("hold-reply"))?;
        match mode {
            Interruption::SiblingVersionFails => fs::write(dir.join("version-unavailable"), [])?,
            Interruption::SiblingRevoked => fs::write(dir.join("revoke-sibling"), [])?,
            Interruption::ChangedReceiver => fs::write(dir.join("unkeyed"), [])?,
            Interruption::RevokedGrant => fs::write(dir.join("revoke"), [])?,
            _ => (),
        }
        Host::launch(dir, "recover")?.finish().await?;
    }
    let paused = store.load(&thread()).await?;
    assert_eq!(
        paused.effects.get(&review.call.id),
        Some(&Effect::Reconcile(intent.clone()))
    );
    assert!(!paused.completed.contains_key(&review.call.id));
    assert_eq!(paused.state["messages"], crashed.state["messages"]);
    assert!(
        paused.state["updates"]
            .as_object()
            .expect("updates")
            .is_empty()
    );
    Host::launch(dir, "recover")?.finish().await?;
    assert_eq!(paused, store.load(&thread()).await?);
    assert_eq!(receiver.audit().await?, original);
    assert_eq!(requests(dir)?.len(), 1);
    capture(dir, &scenario, "recovered", &paused, &original)?;
    println!(
        "{mode:?}: reconciliation revision {} remained parked with unknown outcome {:?}, receiver {original:?}",
        paused.revision, intent
    );
    Ok(())
}
