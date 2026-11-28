use super::{driver::Result, remote::RemoteHost, review::requests};
use futures_util::{StreamExt, pin_mut};
use ironweave::Message;
use ironweave_client::{Decision, RunStatus, Update};
use ironweave_runtime::{AgentBookkeeping, Checkpoint};
use reservation_agent::{CALL, SCHEMA, VERSION, definition, receiver::Receiver};
use serde_json::{Value, json};
use std::{fs, time::Duration};

pub fn input() -> Value {
    json!({"messages":[Message::user("Reserve two units of SKU-7")]})
}

pub async fn begin(host: &mut RemoteHost) -> Result<(String, u64, u32)> {
    fs::write(host.dir.join("hold-fragment"), [])?;
    host.client.create_thread(Some("stock")).await?;
    let submit = host
        .client
        .submit_agent("stock", "first", 0, "reservation", VERSION, input())
        .await?;
    let again = host
        .client
        .submit_agent("stock", "first", 0, "reservation", VERSION, input())
        .await?;
    assert_eq!(submit.run, again.run);
    let id = submit.run;
    assert_eq!(
        host.checkpoint(&id).await?.graph,
        *definition(&host.dir, VERSION, SCHEMA).graph_version()
    );
    let cursor = {
        let ready = host.client.watch(&id, 0);
        pin_mut!(ready);
        let first = tokio::time::timeout(Duration::from_secs(5), ready.next())
            .await?
            .ok_or("no queued event")??;
        assert!(matches!(&first,Update::Event(e) if e.payload["kind"]=="queued"));
        first.cursor()
    };
    println!("backend=worker run={id} durable subscription detached after queued cursor={cursor}");
    let pid = host.start_worker(VERSION)?;
    host.gate("model.jsonl").await?;
    Ok((id, cursor, pid))
}

pub async fn pending(host: &mut RemoteHost) -> Result<(String, Checkpoint, u64, u32)> {
    let (id, cursor, pid) = begin(host).await?;
    super::output::observe_first(host, &id).await?;
    fs::write(host.dir.join("complete-model"), [])?;
    let cp = host.until(&id, RunStatus::Paused).await?;
    let review = cp.interrupt.as_ref().ok_or("missing reservation review")?;
    assert_eq!(review.call.provider_call_id.as_deref(), Some(CALL));
    assert_eq!(review.call.arguments, json!({"sku":"SKU-7","quantity":2}));
    assert_eq!(review.revision, cp.revision);
    assert_eq!(requests(&host.dir)?.len(), 1);
    let ledger = Receiver::open(&host.dir).await?.audit().await?;
    assert!(ledger.attempts.is_empty() && ledger.reservations.is_empty());
    println!(
        "parked worker={pid} run={id} revision={} call={} ledger={ledger:?}",
        cp.revision, review.call.id
    );
    Ok((id, cp, cursor, pid))
}

pub async fn approve_after_restart(
    host: &mut RemoteHost,
    id: &str,
    cp: &Checkpoint,
    original: u32,
) -> Result<u32> {
    assert_eq!(host.stop_worker()?, original);
    let replacement = host.start_worker(VERSION)?;
    assert_ne!(original, replacement);
    assert_eq!(host.client.status(id).await?.status, RunStatus::Paused);
    assert_eq!(&host.checkpoint(id).await?, cp);
    assert_eq!(requests(&host.dir)?.len(), 1);
    let ledger = Receiver::open(&host.dir).await?.audit().await?;
    assert!(ledger.attempts.is_empty() && ledger.reservations.is_empty());
    let review = cp.interrupt.as_ref().ok_or("missing saved review")?;
    host.client
        .decide(id, &review.interrupt, review.revision, Decision::Approve)
        .await?;
    println!(
        "replacement={replacement} accepted approval at revision {}, before delivery ledger={ledger:?}",
        review.revision
    );
    Ok(replacement)
}

pub async fn registered() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut host = RemoteHost::launch(dir.path()).await?;
    let (id, cp, _, pid) = pending(&mut host).await?;
    approve_after_restart(&mut host, &id, &cp, pid).await?;
    let end = host.until(&id, RunStatus::Completed).await?;
    let ledger = Receiver::open(dir.path()).await?.audit().await?;
    super::recovery_result::completed(dir.path(), &end, &cp.interrupt.unwrap(), &ledger)?;
    assert_eq!(
        Receiver::open(dir.path())
            .await?
            .audit()
            .await?
            .attempts
            .len(),
        1
    );
    host.stop_worker()?;
    let other = host
        .client
        .submit_agent(
            "stock",
            "other-version",
            end.revision,
            "reservation",
            "2",
            input(),
        )
        .await;
    assert!(
        matches!(other, Err(ironweave_client::Error::Conflict)),
        "{other:?}"
    );
    assert_eq!(host.checkpoint(&id).await?, end);
    let previous: Vec<Message> = serde_json::from_value(end.state["messages"].clone())?;
    let next = Message::user("Reserve two more");
    let follow = host
        .client
        .submit_agent(
            "stock",
            "next",
            end.revision,
            "reservation",
            VERSION,
            json!({"messages":[next.clone()]}),
        )
        .await?;
    let cp = host.checkpoint(&follow.run).await?;
    let expected: Vec<_> = previous.into_iter().chain([next]).collect();
    assert_eq!(cp.state["messages"], json!(expected));
    assert!(cp.effects.is_empty() && cp.decisions.is_empty() && cp.charged_tools.is_empty());
    assert!(
        matches!(cp.bookkeeping,Some(AgentBookkeeping::V1(a)) if a.model_calls==0 && a.tool_calls==0)
    );
    assert_eq!(cp.next, ["model"]);
    host.close().await
}
