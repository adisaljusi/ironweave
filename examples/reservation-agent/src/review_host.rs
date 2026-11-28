use ironweave::agent::{AgentDefinition, DurableAgentOutcome};
use ironweave_runtime::{Decision, Review};
use ironweave_sqlite::SqliteCheckpoints;
use reservation_agent::{config, request, thread};
use std::{error::Error, fs, path::Path, sync::Arc};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub async fn run(
    dir: &Path,
    def: AgentDefinition,
    store: SqliteCheckpoints,
    mode: &str,
) -> Result<()> {
    let store = Arc::new(reservation_agent::gates::ReceiptGate::new(
        Arc::new(store),
        dir,
    ));
    let outcome = if mode == "review" {
        let mut limits = config();
        limits.model_call_budget = 4;
        limits.tool_call_budget = 2;
        let mut run = def
            .start(store.clone(), thread(), request()?, limits)
            .await?;
        if !dir.join("complete-model").exists() {
            let observer = run.observer().ok_or("missing live observer")?;
            while let Some(event) = observer.recv().await? {
                if matches!(event.kind,ironweave::agent::EventKind::Custom{payload,..} if payload["delta"]==reservation_agent::FRAGMENT)
                {
                    fs::write(dir.join("saw-fragment"), [])?;
                    break;
                }
            }
        }
        run.wait().await?
    } else {
        def.resume(store.clone(), thread(), config())
            .await?
            .wait()
            .await?
    };
    let DurableAgentOutcome::PendingApproval(review) = outcome else {
        return Err(format!("expected pending approval, got {outcome:?}").into());
    };
    let marker = if mode == "review" {
        "pending"
    } else {
        "reopened"
    };
    let path = dir.join(marker);
    let temp = path.with_extension("tmp");
    fs::write(&temp, serde_json::to_vec(&review)?)?;
    fs::rename(temp, path)?;
    if mode == "review" {
        std::future::pending::<()>().await;
    }
    let approval = dir.join("approve-review");
    while !approval.exists() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let reviewed: Review = serde_json::from_slice(&fs::read(approval)?)?;
    def.decide(
        store.as_ref(),
        &thread(),
        &config(),
        &reviewed,
        Decision::Approve,
    )
    .await?;
    match def.resume(store, thread(), config()).await?.wait().await? {
        DurableAgentOutcome::Completed(_) => Ok(()),
        DurableAgentOutcome::Retryable(intent) => {
            fs::write(dir.join("retryable.json"), serde_json::to_vec(&intent)?)?;
            println!("keyed delivery may be retried explicitly {intent:?}");
            Ok(())
        }
        DurableAgentOutcome::Reconciliation(intent) => {
            println!("parked for reconciliation {intent:?}");
            Ok(())
        }
        other => Err(format!("approved reservation failed: {other:?}").into()),
    }
}
