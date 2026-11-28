use super::{
    driver::Result,
    recovery::assert_cut,
    recovery_result::completed,
    remote::RemoteHost,
    review::requests,
    worker::{approve_after_restart, pending},
};
use futures_util::{StreamExt, pin_mut};
use ironweave_client::{RunStatus, Update};
use ironweave_runtime::{Checkpoint, Effect};
use reservation_agent::{
    VERSION,
    receiver::{Ledger, Receiver},
};
use std::{fs, path::PathBuf, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cut {
    Receipt,
    Keyed,
    Unkeyed,
}

pub async fn recorded() -> Result<()> {
    run(Cut::Receipt).await
}
pub async fn keyed() -> Result<()> {
    run(Cut::Keyed).await
}
pub async fn unknown() -> Result<()> {
    run(Cut::Unkeyed).await
}

fn evidence(name: &str, contents: &str) -> Result<()> {
    if let Some(path) = std::env::var_os("RESERVATION_EVIDENCE_DIR") {
        let path = PathBuf::from(path);
        fs::create_dir_all(&path)?;
        fs::write(path.join(name), contents)?;
    }
    Ok(())
}

fn capture(label: &str, cp: &Checkpoint, ledger: &Ledger) -> Result<()> {
    evidence(
        &format!("{label}-checkpoint.json"),
        &serde_json::to_string_pretty(cp)?,
    )?;
    evidence(&format!("{label}-receiver.txt"), &format!("{ledger:#?}"))?;
    Ok(())
}

pub async fn replay(
    host: &RemoteHost,
    id: &str,
    after: u64,
    cp: &Checkpoint,
    status: &str,
) -> Result<u64> {
    let stream = host.client.watch(id, after);
    pin_mut!(stream);
    let mut cursor = after;
    let mut entries = Vec::new();
    loop {
        let update = tokio::time::timeout(Duration::from_secs(8), stream.next())
            .await?
            .ok_or("stream ended before checkpoint")??;
        assert_eq!(
            update.cursor(),
            cursor + 1,
            "retained durable journal must have consecutive cursors"
        );
        cursor = update.cursor();
        entries.push(serde_json::to_value(&update)?);
        let matched = match update {
            Update::Event(e) => {
                let record: Checkpoint =
                    serde_json::from_value(host.client.checkpoint(id, e.revision).await?)?;
                assert_eq!(&record.run, id);
                e.payload["kind"] == status && &record == cp
            }
            Update::Snapshot(_) => {
                return Err("unexpected snapshot during retained-cursor replay".into());
            }
        };
        if matched {
            break;
        }
    }
    evidence(
        &format!("replay-{}.json", cp.revision),
        &serde_json::to_string_pretty(&entries)?,
    )?;
    println!(
        "reconnected after {after}, durable cursor={cursor} status={status} revision={}",
        cp.revision
    );
    Ok(cursor)
}

async fn run(cut: Cut) -> Result<()> {
    assert_eq!(std::env::var("RESERVATION_HOST")?, "worker");
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let (hold, gate) = if cut == Cut::Receipt {
        ("hold-receipt", "receipt-committed")
    } else {
        ("hold-reply", "receiver-committed")
    };
    fs::write(dir.join(hold), [])?;
    if cut == Cut::Unkeyed {
        fs::write(dir.join("unkeyed"), [])?;
    }
    let mut host = RemoteHost::launch(dir).await?;
    let (id, cp, cursor, first) = pending(&mut host).await?;
    let review = cp.interrupt.as_ref().ok_or("no approval")?;
    let receiver = Receiver::open(dir).await?;
    capture("pending", &cp, &receiver.audit().await?)?;
    let cursor = replay(&host, &id, cursor, &cp, "paused").await?;
    let active = approve_after_restart(&mut host, &id, &cp, first).await?;
    host.gate(gate).await?;
    let crashed = host.checkpoint(&id).await?;
    let before = receiver.audit().await?;
    assert_cut(&crashed, review, &before, cut == Cut::Receipt);
    capture("active-crash", &crashed, &before)?;
    assert_eq!(requests(dir)?.len(), 1);
    host.crash_active(&crashed, active).await?;
    assert_eq!(receiver.audit().await?, before);
    fs::remove_file(dir.join(hold))?;
    let recovered = host.start_worker(VERSION)?;
    assert_ne!(active, recovered);
    println!(
        "backend=worker original={first} active={active} replacement={recovered} run={id} call={}",
        review.call.id
    );
    let end = host
        .until(
            &id,
            if cut == Cut::Unkeyed {
                RunStatus::Paused
            } else {
                RunStatus::Completed
            },
        )
        .await?;
    let ledger = receiver.audit().await?;
    assert_eq!(ledger.reservations, before.reservations);
    assert_eq!(ledger.attempts.len(), if cut == Cut::Keyed { 2 } else { 1 });
    assert!(ledger.attempts.iter().all(|a| a == &before.attempts[0]));
    capture("recovered", &end, &ledger)?;
    if cut == Cut::Unkeyed {
        let Effect::Dispatched(intent) = &crashed.effects[&review.call.id] else {
            panic!("missing dispatched intent")
        };
        assert_eq!(
            end.effects[&review.call.id],
            Effect::Reconcile(intent.clone())
        );
        assert_eq!(requests(dir)?.len(), 1);
        let info = serde_json::to_value(host.client.status(&id).await?)?;
        assert_eq!(info["pause_reason"], "reconciliation");
        host.stop_worker()?;
        host.start_worker(VERSION)?;
        assert_eq!(host.checkpoint(&id).await?, end);
        assert_eq!(receiver.audit().await?, ledger);
        replay(&host, &id, cursor, &end, "paused").await?;
    } else {
        completed(dir, &end, review, &ledger)?;
        let mut history = Vec::new();
        for revision in 1..=end.revision {
            history.push(serde_json::from_value(
                host.client.checkpoint(&id, revision).await?,
            )?);
        }
        super::review::one_result_commit(&history)?;
        replay(&host, &id, cursor, &end, "completed").await?;
    }
    evidence("model.jsonl", &fs::read_to_string(dir.join("model.jsonl"))?)?;
    host.close().await
}
