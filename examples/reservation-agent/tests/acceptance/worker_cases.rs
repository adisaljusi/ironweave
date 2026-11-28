#[path = "remote.rs"]
mod remote;
#[path = "worker.rs"]
mod worker;

#[tokio::test]
async fn worker_runs_registered_definition() -> driver::Result<()> {
    worker::registered().await
}

#[path = "worker_negative.rs"]
mod worker_negative;

#[tokio::test]
async fn worker_rejects_wrong_definition() -> driver::Result<()> {
    worker_negative::rejects().await
}

#[path = "worker_recovery.rs"]
mod worker_recovery;
