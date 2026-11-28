#[path = "output.rs"]
mod output;

#[tokio::test]
async fn live_text_precedes_completion() -> driver::Result<()> {
    output::live().await
}

#[path = "reconnect.rs"]
mod reconnect;

#[tokio::test]
async fn reconnect_recovers_committed_state() -> driver::Result<()> {
    reconnect::run().await
}
