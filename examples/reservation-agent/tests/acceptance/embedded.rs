use super::driver::{Host, Result};
use ironweave::{ContentBlock, Message, Role};
use ironweave_runtime::{AgentBookkeeping, Checkpoint, CheckpointStore};
use ironweave_sqlite::SqliteCheckpoints;
use reservation_agent::*;
use serde_json::json;
use std::{fs, path::Path};

async fn proposal(dir: &Path) -> Result<Checkpoint> {
    let mut host = Host::launch(dir, "start")?;
    host.gate(&dir.join("observed-fragment")).await?;
    assert_eq!(fs::read_to_string(dir.join("observed-fragment"))?, FRAGMENT);
    let store = SqliteCheckpoints::open(dir.join("checkpoint.db")).await?;
    let unfinished = store.load(&thread()).await?;
    assert_eq!(unfinished.step, 0);
    println!("viewer received {FRAGMENT:?} with model turn uncommitted");
    fs::write(dir.join("complete-model"), [])?;
    host.gate(&dir.join("committed-turn")).await?;
    let cp = store.load(&thread()).await?;
    assert_eq!(cp.owner, thread());
    assert_eq!(cp.run, RUN);
    assert_eq!(cp.graph, *definition(dir, VERSION, SCHEMA).graph_version());
    assert_eq!(cp.graph.schema, SCHEMA);
    assert_eq!(cp.step, 1);
    assert_eq!(cp.next, ["tools"]);
    assert_eq!(
        cp.state["messages"],
        json!([
            Message::user("Reserve two units of SKU-7"),
            Message {
                role: Role::Assistant,
                content: vec![
                    ContentBlock::text(FRAGMENT),
                    ContentBlock::ToolCall {
                        call_id: CALL.into(),
                        name: "reserve_stock".into(),
                        arguments: json!({"sku":"SKU-7","quantity":2})
                    }
                ]
            }
        ])
    );
    host.kill_and_join()?;
    Ok(cp)
}

pub async fn streams_and_resumes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let committed = proposal(path).await?;
    fs::write(path.join("provider-offline"), [])?;
    Host::launch(path, "inspect")?.finish().await?;
    let reopened: Checkpoint = serde_json::from_slice(&fs::read(path.join("inspected.json"))?)?;
    assert_eq!(reopened, committed);
    assert_eq!(
        fs::read_to_string(path.join("model.jsonl"))?
            .lines()
            .count(),
        1
    );
    assert!(
        receiver::Receiver::open(path)
            .await?
            .audit()
            .await?
            .attempts
            .is_empty()
    );
    println!(
        "replacement reopened revision {} graph {:?}, next {:?}, proposal {CALL}; 1 provider request, 0 receiver attempts",
        reopened.revision, reopened.graph, reopened.next
    );
    Ok(())
}

pub async fn rejects_incompatible() -> Result<()> {
    exhausted_budget(true).await?;
    exhausted_budget(false).await
}

async fn exhausted_budget(retry: bool) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let budget = if retry {
        fs::write(path.join("with-retry"), [])?;
        fs::write(path.join("rate-limit-next"), [])?;
        2
    } else {
        1
    };
    let mut first = Host::launch(path, "start")?;
    first.gate(&path.join("observed-fragment")).await?;
    let store = SqliteCheckpoints::open(path.join("checkpoint.db")).await?;
    let interrupted = store.load(&thread()).await?;
    assert_eq!(interrupted.step, 0);
    assert_eq!(interrupted.next, ["model"]);
    let Some(AgentBookkeeping::V1(allowance)) = &interrupted.bookkeeping else {
        return Err("missing persisted allowance for the interrupted provider".into());
    };
    assert_eq!(
        (allowance.model_calls, allowance.model_budget),
        (budget as u64, budget as u64)
    );
    assert_eq!(allowance.tool_calls, 0);
    if retry {
        assert!(path.join("rate-limit-returned").exists());
        println!(
            "rate-limited first attempt; middleware retry streamed fragment before process termination"
        );
    }
    assert_eq!(
        fs::read_to_string(path.join("model.jsonl"))?
            .lines()
            .count(),
        budget
    );
    first.kill_and_join()?;
    fs::write(path.join("provider-offline"), [])?;
    for mode in ["wrong-version", "wrong-schema", "missing-binding"] {
        Host::launch(path, mode)?.finish().await?;
        assert_eq!(store.load(&thread()).await?, interrupted);
        assert_eq!(
            fs::read_to_string(path.join("model.jsonl"))?
                .lines()
                .count(),
            budget
        );
        assert!(
            receiver::Receiver::open(path)
                .await?
                .audit()
                .await?
                .attempts
                .is_empty()
        );
        println!(
            "{mode} rejected before I/O; revision {} intact",
            interrupted.revision
        );
    }
    Host::launch(path, "inspect")?.finish().await?;
    let reopened: Checkpoint = serde_json::from_slice(&fs::read(path.join("inspected.json"))?)?;
    assert_eq!(reopened, interrupted);
    Host::launch(path, "resume")?.finish().await?;
    let count = fs::read_to_string(path.join("model.jsonl"))?
        .lines()
        .count();
    assert_eq!(
        count, budget,
        "replacement exceeded the original model budget"
    );
    let reason = fs::read_to_string(path.join("failure"))?;
    assert!(reason.contains("model call budget exhausted"), "{reason}");
    let failed = store.load(&thread()).await?;
    assert!(
        failed.revision > interrupted.revision,
        "terminal failure must be committed"
    );
    Host::launch(path, "resume")?.finish().await?;
    assert_eq!(fs::read_to_string(path.join("failure"))?, reason);
    assert_eq!(
        store.load(&thread()).await?,
        failed,
        "reopening a terminal run must not consume another revision"
    );
    assert_eq!(
        fs::read_to_string(path.join("model.jsonl"))?
            .lines()
            .count(),
        budget
    );
    assert!(
        receiver::Receiver::open(path)
            .await?
            .audit()
            .await?
            .attempts
            .is_empty()
    );
    println!(
        "fresh host with allowance 32 recovered original budget {budget} spent before interruption; {count} provider requests, 0 receiver attempts"
    );
    Ok(())
}
