#[path = "recovery.rs"]
mod recovery;
#[path = "recovery_result.rs"]
mod recovery_result;

fn worker_selected() -> driver::Result<bool> {
    match std::env::var("RESERVATION_HOST").as_deref() {
        Err(std::env::VarError::NotPresent) | Ok("embedded") => {
            println!("backend=embedded");
            Ok(false)
        }
        Ok("worker") => {
            println!("backend=worker");
            Ok(true)
        }
        _ => Err("RESERVATION_HOST must be embedded or worker".into()),
    }
}

#[tokio::test]
async fn recorded_receipt_is_reused() -> driver::Result<()> {
    if worker_selected()? {
        worker_recovery::recorded().await
    } else {
        recovery::recorded().await
    }
}

#[tokio::test]
async fn keyed_retry_reuses_operation_key() -> driver::Result<()> {
    if worker_selected()? {
        worker_recovery::keyed().await
    } else {
        recovery::keyed().await
    }
}

#[tokio::test]
async fn unknown_outcome_requires_reconciliation() -> driver::Result<()> {
    if worker_selected()? {
        worker_recovery::unknown().await
    } else {
        recovery::unknown().await
    }
}
