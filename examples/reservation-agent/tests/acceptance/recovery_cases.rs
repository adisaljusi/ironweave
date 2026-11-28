#[path = "recovery.rs"]
mod recovery;
#[path = "recovery_result.rs"]
mod recovery_result;

#[tokio::test]
async fn recorded_receipt_is_reused() -> driver::Result<()> {
    recovery::recorded().await
}

#[tokio::test]
async fn keyed_retry_reuses_operation_key() -> driver::Result<()> {
    recovery::keyed().await
}

#[tokio::test]
async fn unknown_outcome_requires_reconciliation() -> driver::Result<()> {
    recovery::unknown().await
}
