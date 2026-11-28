#[path = "acceptance/driver.rs"]
mod driver;
#[path = "acceptance/embedded.rs"]
mod embedded;

#[tokio::test]
async fn embedded_definition_streams_and_resumes() -> driver::Result<()> {
    embedded::streams_and_resumes().await
}

#[tokio::test]
async fn incompatible_definition_stops_before_io() -> driver::Result<()> {
    embedded::rejects_incompatible().await
}
