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
    let store = Arc::new(store);
    let outcome = if mode == "review" {
        let mut limits = config();
        limits.model_call_budget = 4;
        limits.tool_call_budget = 2;
        def.start(store.clone(), thread(), request()?, limits)
            .await?
            .wait()
            .await?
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
        other => Err(format!("approved reservation failed: {other:?}").into()),
    }
}
