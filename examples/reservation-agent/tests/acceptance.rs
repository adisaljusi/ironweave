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

#[path = "acceptance/review.rs"]
mod review;

#[tokio::test]
async fn pending_review_survives_restart() -> driver::Result<()> {
    review::survives_restart().await
}

#[path = "acceptance/stale.rs"]
mod stale;

#[tokio::test]
async fn stale_approval_cannot_dispatch() -> driver::Result<()> {
    stale::decision_limits().await?;
    stale::invalid_sibling_and_revocation().await?;
    stale::reused_provider_id().await
}

include!("acceptance/recovery_cases.rs");

include!("acceptance/worker_cases.rs");

include!("acceptance/output_cases.rs");
