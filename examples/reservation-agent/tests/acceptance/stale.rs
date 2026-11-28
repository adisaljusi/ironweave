use super::{driver::Result, review::pending};
use ironweave::agent::{AgentError, DurableAgentOutcome};
use ironweave_runtime::{CheckpointStore, Decision, RecoveryError};
use ironweave_sqlite::SqliteCheckpoints;
use reservation_agent::{receiver::Receiver, *};
use std::sync::Arc;

pub async fn decision_limits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let (mut child, cp, review) = pending(path).await?;
    child.kill_and_join()?;
    let store = Arc::new(SqliteCheckpoints::open(path.join("checkpoint.db")).await?);
    let def = definition(path, VERSION, SCHEMA);
    let receiver = Receiver::open(path).await?;
    let mut stale = review.clone();
    stale.revision -= 1;
    let mut wrong = review.clone();
    wrong.call.id.push_str("/wrong");
    for invalid in [stale, wrong] {
        let decision = def
            .decide(
                store.as_ref(),
                &thread(),
                &config(),
                &invalid,
                Decision::Approve,
            )
            .await;
        assert!(
            matches!(decision, Err(AgentError::Recovery(RecoveryError::Conflict))),
            "{decision:?}"
        );
        assert_eq!(cp, store.load(&thread()).await?);
        assert!(receiver.audit().await?.attempts.is_empty());
    }
    println!(
        "stale revision and substituted logical call rejected; original review and zero receiver attempts preserved"
    );
    let mut limited = config();
    limited.tool_call_budget = 0;
    def.decide(
        store.as_ref(),
        &thread(),
        &limited,
        &review,
        Decision::Approve,
    )
    .await?;
    let outcome = def.resume(store, thread(), config()).await?.wait().await?;
    let ledger = receiver.audit().await?;
    assert!(
        ledger.attempts.is_empty(),
        "approval host reduced tool allowance to zero but replacement dispatched: {ledger:?}"
    );
    assert!(matches!(outcome, DurableAgentOutcome::Failed(_)));
    println!("replacement retained zero tool allowance from approval; receiver {ledger:?}");
    Ok(())
}

pub async fn invalid_sibling_and_revocation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    std::fs::write(path.join("complete-model"), [])?;
    std::fs::write(path.join("invalid-sibling"), [])?;
    let store = Arc::new(SqliteCheckpoints::open(path.join("checkpoint.db")).await?);
    let def = definition(path, VERSION, SCHEMA);
    let outcome = def
        .start(store.clone(), thread(), request()?, config())
        .await?
        .wait()
        .await?;
    assert!(
        matches!(outcome,DurableAgentOutcome::Failed(reason) if reason.contains("invalid arguments"))
    );
    assert!(store.load(&thread()).await?.interrupt.is_none());
    assert!(
        Receiver::open(path)
            .await?
            .audit()
            .await?
            .attempts
            .is_empty()
    );
    println!("invalid sibling failed before review or any receiver attempt");

    let denied = tempfile::tempdir()?;
    let path = denied.path();
    let (mut first, original, review) = pending(path).await?;
    first.kill_and_join()?;
    let store = Arc::new(SqliteCheckpoints::open(path.join("checkpoint.db")).await?);
    let def = definition(path, VERSION, SCHEMA);
    let mut revoked = config();
    revoked.context = ironweave::ToolContext::new("operator", Vec::<String>::new());
    assert!(matches!(
        def.decide(
            store.as_ref(),
            &thread(),
            &revoked,
            &review,
            Decision::Approve
        )
        .await,
        Err(AgentError::Tool(ironweave::ToolError::Denied(_)))
    ));
    assert_eq!(store.load(&thread()).await?, original);
    for wrong in [
        Decision::Edit(serde_json::json!({"sku":"SKU-7","quantity":"invalid"})),
        Decision::ExternalResult(serde_json::json!({"receipt":"invented"})),
    ] {
        assert!(
            def.decide(store.as_ref(), &thread(), &config(), &review, wrong)
                .await
                .is_err()
        );
        assert_eq!(store.load(&thread()).await?, original);
    }
    def.decide(
        store.as_ref(),
        &thread(),
        &config(),
        &review,
        Decision::Approve,
    )
    .await?;
    let outcome = def.resume(store, thread(), revoked).await?.wait().await?;
    assert!(matches!(outcome, DurableAgentOutcome::Failed(_)));
    let ledger = Receiver::open(path).await?.audit().await?;
    assert!(ledger.attempts.is_empty());
    println!("revoked grant denied review and post-approval dispatch; receiver {ledger:?}");
    Ok(())
}

pub async fn reused_provider_id() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    std::fs::write(path.join("reuse-provider-id"), [])?;
    let (mut first, _, one) = pending(path).await?;
    first.kill_and_join()?;
    let store = Arc::new(SqliteCheckpoints::open(path.join("checkpoint.db")).await?);
    let def = definition(path, VERSION, SCHEMA);
    let receiver = Receiver::open(path).await?;
    def.decide(
        store.as_ref(),
        &thread(),
        &config(),
        &one,
        Decision::Approve,
    )
    .await?;
    let outcome = def
        .resume(store.clone(), thread(), config())
        .await?
        .wait()
        .await?;
    let DurableAgentOutcome::PendingApproval(two) = outcome else {
        panic!("new proposal reused an earlier authorization: {outcome:?}")
    };
    assert_eq!(one.call.provider_call_id, two.call.provider_call_id);
    assert_ne!(one.call.id, two.call.id);
    assert_eq!(
        two.call.arguments,
        serde_json::json!({"sku":"SKU-7","quantity":1})
    );
    let previous = receiver.audit().await?;
    assert_eq!(
        (previous.attempts.len(), previous.reservations.len()),
        (1, 1)
    );
    for old in [
        one.clone(),
        ironweave_runtime::Review {
            revision: two.revision,
            ..one
        },
    ] {
        assert!(matches!(
            def.decide(
                store.as_ref(),
                &thread(),
                &config(),
                &old,
                Decision::Approve
            )
            .await,
            Err(AgentError::Recovery(RecoveryError::Conflict))
        ));
        assert_eq!(receiver.audit().await?, previous);
    }
    def.decide(
        store.as_ref(),
        &thread(),
        &config(),
        &two,
        Decision::Approve,
    )
    .await?;
    assert!(matches!(
        def.resume(store.clone(), thread(), config())
            .await?
            .wait()
            .await?,
        DurableAgentOutcome::Completed(_)
    ));
    assert!(matches!(
        def.decide(
            store.as_ref(),
            &thread(),
            &config(),
            &two,
            Decision::Approve
        )
        .await,
        Err(AgentError::Recovery(RecoveryError::Conflict))
    ));
    let ledger = receiver.audit().await?;
    assert_eq!((ledger.attempts.len(), ledger.reservations.len()), (2, 2));
    assert_ne!(ledger.attempts[0].key, ledger.attempts[1].key);
    assert_eq!(
        ledger
            .attempts
            .iter()
            .map(|a| a.quantity)
            .collect::<Vec<_>>(),
        [2, 1]
    );
    assert_ne!(
        ledger.reservations[0].receipt,
        ledger.reservations[1].receipt
    );
    assert_eq!(super::review::requests(path)?.len(), 3);
    println!(
        "reused provider call ID {CALL} required a fresh review and original decision remained consumed; ledger {ledger:?}"
    );
    Ok(())
}
