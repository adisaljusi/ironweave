use super::{
    driver::Result,
    output::observe_first,
    remote::RemoteHost,
    worker::{begin, pending},
    worker_recovery::replay,
};
use futures_util::StreamExt;
use ironweave_client::{Decision, LiveOutput, RunStatus, Update};
use ironweave_runtime::Checkpoint;
use reservation_agent::{VERSION, receiver::Receiver};
use std::{fs, time::Duration};

pub async fn run() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("event-window"), "3")?;
    RemoteHost::scenario(dir.path(), expired).await?;
    let dir = tempfile::tempdir()?;
    RemoteHost::scenario(dir.path(), retained).await
}

async fn expired(host: &mut RemoteHost) -> Result<()> {
    let (id, pending, saved, worker) = pending(host).await?;
    let review = pending.interrupt.as_ref().ok_or("missing review")?;
    let client = host.client.clone();
    let base = fs::read_to_string(host.dir.join("endpoint"))?;
    let http = reqwest::Client::new();
    let expired = http
        .get(format!("{base}/v1/runs/{id}/events"))
        .bearer_auth("a")
        .header("Last-Event-ID", saved)
        .send()
        .await?;
    assert_eq!(expired.status(), reqwest::StatusCode::GONE);
    let notice: serde_json::Value = expired.json().await?;
    assert_eq!(notice["snapshot"], format!("/v1/runs/{id}/snapshot"));
    let advertised: serde_json::Value = http
        .get(format!(
            "{base}{}",
            notice["snapshot"]
                .as_str()
                .ok_or("missing snapshot source")?
        ))
        .bearer_auth("a")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(advertised["checkpoint"], serde_json::to_value(&pending)?);
    let mut events = Box::pin(client.watch(&id, saved));
    let first = tokio::time::timeout(Duration::from_secs(8), events.next())
        .await?
        .ok_or("snapshot stream closed")??;
    let Update::Snapshot(snapshot) = first else {
        return Err(format!(
            "expired cursor {saved} must replace the local checkpoint, got {first:?}"
        )
        .into());
    };
    assert!(snapshot.cursor > saved);
    assert_eq!(advertised["cursor"], snapshot.cursor);
    assert_eq!(snapshot.status, RunStatus::Paused);
    assert_eq!(serde_json::to_value(&pending)?, snapshot.checkpoint);
    assert_eq!(host.stop_worker()?, worker);
    host.client
        .decide(&id, &review.interrupt, review.revision, Decision::Approve)
        .await?;
    let next = tokio::time::timeout(Duration::from_secs(8), events.next())
        .await?
        .ok_or("stream closed after snapshot")??;
    let Update::Event(control) = next else {
        return Err("expected control immediately after snapshot".into());
    };
    assert_eq!(control.cursor, snapshot.cursor + 1);
    let approved: Checkpoint =
        serde_json::from_value(client.checkpoint(&id, control.revision).await?)?;
    assert_eq!(approved.decisions[&review.call.id].review, *review);
    println!(
        "expired cursor {saved} replaced local proposal from snapshot cursor {}, revision {}; next cursor {} references exact approval revision {}",
        snapshot.cursor, pending.revision, control.cursor, approved.revision
    );
    drop(events);
    host.start_worker(VERSION)?;
    let end = host.until(&id, RunStatus::Completed).await?;
    let mut later = Box::pin(host.client.watch(&id, saved));
    let Some(Ok(Update::Snapshot(final_state))) = later.next().await else {
        return Err("missing terminal snapshot".into());
    };
    assert_eq!(final_state.checkpoint, serde_json::to_value(&end)?);
    assert_eq!(final_state.status, RunStatus::Completed);
    Ok(())
}

async fn retained(host: &mut RemoteHost) -> Result<()> {
    fs::write(host.dir.join("probe-output"), [])?;
    fs::write(host.dir.join("probe-lease"), [])?;
    let (id, cursor, pid) = begin(host).await?;
    observe_first(host, &id).await?;
    let client = host.client.clone();
    let mut live = Box::pin(client.live_output(&id));
    let Some(Ok(LiveOutput::Ready {
        epoch: first_epoch, ..
    })) = live.next().await
    else {
        return Err("reattachment not ready".into());
    };
    fs::write(host.dir.join("next-text"), [])?;
    let mut recovered = String::new();
    for expected_bytes in [4095, 6] {
        let frame = tokio::time::timeout(Duration::from_secs(8), live.next())
            .await?
            .ok_or("missing new UTF-8 output")??;
        let LiveOutput::Text {
            delta,
            epoch,
            attempt,
            ..
        } = frame
        else {
            return Err("expected head-only text".into());
        };
        assert_eq!(
            (epoch, attempt, delta.len()),
            (first_epoch, 1, expected_bytes)
        );
        recovered.push_str(&delta);
    }
    assert_eq!(recovered, format!("{}€END", "x".repeat(4095)));
    println!(
        "reattached at epoch {first_epoch}, skipped old fragment and reconstructed 4101 UTF-8 bytes from 4095+6"
    );
    fs::write(host.dir.join("burst"), [])?;
    tokio::time::timeout(Duration::from_secs(8), async {
        while let Some(frame) = live.next().await {
            match frame? {
                LiveOutput::Gap { epoch, .. } if epoch == first_epoch => return Ok(()),
                LiveOutput::Text { delta, .. } if delta == "b" => (),
                other => return Err(format!("unexpected lag observation {other:?}").into()),
            }
        }
        Err::<(), Box<dyn std::error::Error>>("burst ended without a gap".into())
    })
    .await??;
    println!(
        "viewer received a gap during the burst; cursor {cursor} is still the saved committed position"
    );
    drop(live);
    fs::write(host.dir.join("complete-model"), [])?;
    let cp = host.until(&id, RunStatus::Paused).await?;
    let pending_cursor = replay(host, &id, cursor, &cp, "paused").await?;
    let review = cp.interrupt.as_ref().ok_or("missing review")?;
    assert_eq!(
        cp.state["messages"][1]["content"][0],
        serde_json::to_value(ironweave::ContentBlock::text(format!(
            "{}{}{}",
            reservation_agent::FRAGMENT,
            recovered,
            "b".repeat(2048)
        )))?
    );
    host.gate("retained-lease").await?;
    host.retain_parked_worker()?;
    let mut live = Box::pin(client.live_output(&id));
    assert!(
        matches!(live.next().await,Some(Ok(LiveOutput::Ready{epoch,..})) if epoch==first_epoch)
    );
    fs::write(host.dir.join("hold-receipt"), [])?;
    client
        .decide(&id, &review.interrupt, review.revision, Decision::Approve)
        .await?;
    let replacement = host.start_worker(VERSION)?;
    host.gate("receipt-committed").await?;
    let active_epoch = client.status(&id).await?.epoch;
    assert!(active_epoch > first_epoch);
    tokio::time::timeout(Duration::from_secs(8), async {
        while let Some(frame) = live.next().await {
            match frame? {
                LiveOutput::Gap { epoch, .. } if epoch == active_epoch => return Ok(()),
                LiveOutput::Gap { .. } => (),
                other => return Err(format!("stale frame after reattach: {other:?}").into()),
            }
        }
        Err::<(), Box<dyn std::error::Error>>("missing takeover gap".into())
    })
    .await??;
    fs::write(host.dir.join("check-old-writer"), [])?;
    host.gate("stale-publish-fenced").await?;
    assert_eq!(
        fs::read_to_string(host.dir.join("stale-publish-fenced"))?,
        first_epoch.to_string()
    );
    println!(
        "superseded worker {pid} at epoch {first_epoch} rejected before publishing; viewer observed replacement worker {replacement} epoch {active_epoch} gap"
    );
    // ReceiptGate deliberately suspends its post-CAS await. Recover the real active worker at this boundary.
    let cut = host.checkpoint(&id).await?;
    host.crash_active(&cut, replacement).await?;
    fs::remove_file(host.dir.join("hold-receipt"))?;
    host.start_worker(VERSION)?;
    let end = host.until(&id, RunStatus::Completed).await?;
    let final_cursor = replay(host, &id, pending_cursor, &end, "completed").await?;
    let ledger = Receiver::open(&host.dir).await?.audit().await?;
    super::recovery_result::completed(&host.dir, &end, review, &ledger)?;
    println!(
        "after offline approval and effect, cursor {final_cursor} recovered final committed receipt {}",
        ledger.reservations[0].receipt
    );
    Ok(())
}
