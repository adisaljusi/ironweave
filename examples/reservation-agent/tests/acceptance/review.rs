use super::driver::{Host, Result};
use ironweave::{ContentBlock, Message, Role};
use ironweave_runtime::{AgentBookkeeping, Checkpoint, CheckpointStore, Decision, Effect, Review};
use ironweave_sqlite::SqliteCheckpoints;
use reservation_agent::{receiver::Receiver, *};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn requests(dir: &Path) -> Result<Vec<Value>> {
    fs::read_to_string(dir.join("model.jsonl"))?
        .lines()
        .map(|s| Ok(serde_json::from_str(s)?))
        .collect()
}

pub async fn pending(dir: &Path) -> Result<(Host, Checkpoint, Review)> {
    let mut host = Host::launch(dir, "review")?;
    host.gate(&dir.join("saw-fragment")).await?;
    println!("observer received {FRAGMENT:?} before model completion");
    fs::write(dir.join("complete-model"), [])?;
    host.gate(&dir.join("pending")).await?;
    let store = SqliteCheckpoints::open(dir.join("checkpoint.db")).await?;
    let cp = store.load(&thread()).await?;
    let review: Review = serde_json::from_slice(&fs::read(dir.join("pending"))?)?;
    assert_eq!(cp.interrupt.as_ref(), Some(&review));
    assert_eq!(review.owner, thread());
    assert_eq!(review.run, RUN);
    assert_eq!(review.revision, cp.revision);
    assert!(!review.interrupt.is_empty());
    assert_ne!(review.call.id, CALL);
    assert_eq!(review.call.provider_call_id.as_deref(), Some(CALL));
    assert_eq!(review.call.tool, "reserve_stock");
    assert_eq!(review.call.arguments, json!({"sku":"SKU-7","quantity":2}));
    assert_eq!(review.call.resource_version, None);
    assert_eq!(cp.graph, *definition(dir, VERSION, SCHEMA).graph_version());
    let Some(AgentBookkeeping::V1(allowance)) = &cp.bookkeeping else {
        return Err("missing allowance".into());
    };
    assert_eq!(
        (
            allowance.model_calls,
            allowance.model_budget,
            allowance.tool_budget
        ),
        (1, 4, 2)
    );
    assert_eq!(
        allowance
            .tools
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        if dir.join("availability-sibling").exists() {
            vec!["available_stock", "reserve_stock"]
        } else {
            vec!["reserve_stock"]
        }
    );
    let ledger = Receiver::open(dir).await?.audit().await?;
    assert!(ledger.attempts.is_empty() && ledger.reservations.is_empty());
    assert_eq!(requests(dir)?.len(), 1);
    println!(
        "pending {:?}, graph {:?}, allowance {:?}, receiver {:?}",
        review, cp.graph, allowance, ledger
    );
    Ok((host, cp, review))
}

pub async fn survives_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let (mut host, original, review) = pending(path).await?;
    host.kill_and_join()?;
    let mut replacement = Host::launch(path, "reopen-review")?;
    replacement.gate(&path.join("reopened")).await?;
    let seen: Review = serde_json::from_slice(&fs::read(path.join("reopened"))?)?;
    assert_eq!(seen, review);
    let store = SqliteCheckpoints::open(path.join("checkpoint.db")).await?;
    assert_eq!(original, store.load(&thread()).await?);
    let receiver = Receiver::open(path).await?;
    let ledger = receiver.audit().await?;
    assert!(ledger.attempts.is_empty() && ledger.reservations.is_empty());
    assert_eq!(requests(path)?.len(), 1);
    println!(
        "replacement recovered identical checkpoint revision {}, still 1 model request and 0 delivery attempts",
        original.revision
    );
    let command = path.join("approve-review.tmp");
    fs::write(&command, serde_json::to_vec(&seen)?)?;
    fs::rename(command, path.join("approve-review"))?;
    replacement.finish().await?;
    let end = store.load(&thread()).await?;
    let ledger = receiver.audit().await?;
    let [attempt] = ledger.attempts.as_slice() else {
        panic!("expected one delivery: {ledger:?}")
    };
    let [reservation] = ledger.reservations.as_slice() else {
        panic!("expected one reservation: {ledger:?}")
    };
    assert_eq!(attempt, &reservation.delivery);
    assert_eq!((&*attempt.sku, attempt.quantity), ("SKU-7", 2));
    result_commit(&store, end.revision).await?;
    let decision = &end.decisions[&review.call.id];
    assert_eq!(decision.review, review);
    assert_eq!(decision.decision, Decision::Approve);
    assert_eq!(
        decision.effective_arguments.as_ref(),
        Some(&review.call.arguments)
    );
    let Effect::Receipt { intent, result } = &end.effects[&review.call.id] else {
        panic!("missing completed effect")
    };
    assert_eq!(intent.operation_key, attempt.key);
    assert_eq!(result["output"], reservation.receipt);
    assert_eq!(result["updates"], json!({"reserved_quantity":2}));
    assert_eq!(end.state["updates"], json!({"reserved_quantity":2}));
    let turns = requests(path)?;
    assert_eq!(turns.len(), 2);
    let messages: Vec<Message> = serde_json::from_value(turns[1]["messages"].clone())?;
    let results: Vec<_> = messages.iter().filter(|m| m.role == Role::Tool).collect();
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0].content,
        [ContentBlock::ToolResult {
            call_id: CALL.into(),
            output: reservation.receipt.clone()
        }]
    );
    let complete: Vec<Message> = serde_json::from_value(end.state["messages"].clone())?;
    assert_eq!(
        complete.last().ok_or("missing answer")?.content,
        [ContentBlock::text(format!(
            "Reserved stock: {}",
            reservation.receipt
        ))]
    );
    println!(
        "approved {:?}; independent ledger {:?}; one correlated tool result, final message {:?}",
        decision,
        ledger,
        complete.last()
    );
    Ok(())
}

pub async fn result_commit(store: &SqliteCheckpoints, revision: u64) -> Result<()> {
    let mut history = Vec::new();
    for at in 1..=revision {
        history.push(store.load_revision(&thread(), at).await?);
    }
    one_result_commit(&history)
}

pub fn one_result_commit(history: &[Checkpoint]) -> Result<()> {
    let mut published = Vec::new();
    let mut previous_count = 0;
    for cp in history {
        let revision = cp.revision;
        let messages: Vec<Message> = serde_json::from_value(cp.state["messages"].clone())?;
        let results = messages.iter().filter(|m| m.role == Role::Tool).count();
        if results != previous_count {
            assert_eq!(
                (previous_count, results),
                (0, 1),
                "duplicate or removed tool message"
            );
            published.push(revision);
            previous_count = results;
        }
        let quantity = cp.state["updates"].get("reserved_quantity");
        assert_eq!(
            quantity.and_then(Value::as_u64),
            (results == 1).then_some(2),
            "state update and tool message must first appear at the same revision"
        );
    }
    assert_eq!(published.len(), 1);
    println!(
        "one tool message and one reservation update first became visible together at revision {}",
        published[0]
    );
    Ok(())
}
