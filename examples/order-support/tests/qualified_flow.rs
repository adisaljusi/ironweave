use ironweave_runtime::{CheckpointStore, Effect};
use ironweave_sqlite::SqliteCheckpoints;
use order_support::recovery::{CALL, OrderReceiver, thread};
use serde_json::json;
use std::{error::Error, process::Command};

#[tokio::test]
async fn complete_order() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let output = Command::new(env!("CARGO_BIN_EXE_order-support"))
        .arg("--qualified")
        .arg(dir.path())
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    println!("{}", String::from_utf8_lossy(&output.stdout));
    let store = SqliteCheckpoints::open(dir.path().join("checkpoint.db")).await?;
    let cp = store.load(&thread()).await?;
    let ledger = OrderReceiver::open(dir.path().join("receiver.db"), true)
        .await?
        .audit()
        .await?;
    assert_eq!(
        (ledger.reads, ledger.mutations, ledger.followups),
        (1, 1, 1)
    );
    let Effect::Receipt { intent, result } = &cp.effects[CALL] else {
        panic!("expected receiver receipt")
    };
    assert_eq!(result, &json!({"version":2}));
    assert_eq!(ledger.keys, [Some(intent.operation_key.clone())]);
    assert_eq!(ledger.notes, ["leave at front desk"]);
    assert_eq!(
        cp.state["order"],
        json!({"id":"A-104","status":"processing","version":1})
    );
    assert_eq!(
        cp.state["policy"]["citation"],
        json!({"source_id":"delivery","chunk_id":"bytes-40-95"})
    );
    assert_eq!(
        cp.state["policy"]["text"],
        "Delivery note changes require approval before dispatch."
    );
    let experiment = ironweave_eval::Archive::new(dir.path().join("eval"))
        .experiment("reference", "qualified-order")?;
    let traces: Vec<ironweave_observe::Span> =
        serde_json::from_slice(&std::fs::read(dir.path().join("trace.json"))?)?;
    let source = experiment.dataset.examples()[0]
        .source
        .as_ref()
        .expect("trace-linked example");
    assert!(traces.iter().any(|s| s.trace_id == source.trace_id
        && s.span_id == source.span_id
        && s.parent_run.as_deref() == Some(&cp.run)
        && s.name == "retrieve"
        && s.kind == ironweave_observe::Kind::Tool));
    assert_eq!(experiment.dataset.revision(), 1);
    assert_eq!(
        experiment.results["delivery"].assessment,
        ironweave_eval::Assessment::scored(100)?
    );
    assert_eq!(
        experiment.results["delivery"].output,
        cp.state["policy"]["citation"]
    );
    Ok(())
}

#[path = "qualified_flow/boundaries.rs"]
mod boundaries;

#[tokio::test]
#[ignore = "the release-boundaries test starts this process and observes its exit"]
async fn post_write_worker() -> Result<(), Box<dyn Error>> {
    let directory =
        std::env::var_os("QUALIFIED_ORDER_DIRECTORY").ok_or("expected test directory")?;
    boundaries::crash_worker(std::path::Path::new(&directory)).await
}

#[tokio::test]
async fn release_boundaries() -> Result<(), Box<dyn Error>> {
    for (provider, credential) in [
        ("openai", "OPENAI_API_KEY"),
        ("anthropic", "ANTHROPIC_API_KEY"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_order-support"))
            .args(["--live", provider, "--model", "operator-selected"])
            .env_remove(credential)
            .output()?;
        let failure = String::from_utf8(output.stderr)?;
        assert!(!output.status.success() && output.stdout.is_empty());
        assert!(
            failure.contains(&format!("missing {credential}; live smoke was not run")),
            "{failure}"
        );
        println!("{provider}: {failure}");
    }
    let directory = tempfile::tempdir()?;
    boundaries::recover(directory.path()).await?;
    boundaries::changed_schema().await
}
