use super::{
    driver::Result,
    remote::RemoteHost,
    worker::{input, pending},
};
use ironweave::{ContentBlock, Message, Role};
use ironweave_client::{Decision, Error, RunStatus};
use reservation_agent::{VERSION, receiver::Receiver};
use serde_json::json;

pub async fn rejects() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let mut host = RemoteHost::launch(path).await?;
    host.client.create_thread(Some("negative")).await?;
    let missing = host
        .client
        .submit_agent(
            "negative",
            "no-version",
            0,
            "reservation",
            "missing",
            input(),
        )
        .await;
    assert!(matches!(missing, Err(Error::Conflict)), "{missing:?}");
    let invalid_inputs = [
        json!({"messages":[Message{role:Role::Assistant,content:vec![ContentBlock::text("request tool")]}]}),
        json!({"messages":[Message{role:Role::User,content:vec![ContentBlock::ToolResult{call_id:"x".into(),output:"fake".into()}]}]}),
        json!({"messages":[Message::user("hello")],"allowed_tools":["reserve_stock"]}),
    ];
    for invalid in invalid_inputs {
        let r = host
            .client
            .submit_agent("negative", "bad-input", 0, "reservation", VERSION, invalid)
            .await;
        assert!(matches!(r, Err(Error::InvalidRequest)), "{r:?}");
    }
    let submitted = host
        .client
        .submit_agent("negative", "same-key", 0, "reservation", VERSION, input())
        .await?;
    let cp = host.checkpoint(&submitted.run).await?;
    let conflict = host
        .client
        .submit_agent("negative", "same-key", 0, "reservation", "2", input())
        .await;
    assert!(matches!(conflict, Err(Error::Conflict)), "{conflict:?}");
    host.start_worker("2")?;
    let failed = host.until(&submitted.run, RunStatus::Failed).await?;
    let row = serde_json::to_value(host.client.status(&submitted.run).await?)?;
    assert_eq!(
        row["error"]["kind"], "incompatible_definition",
        "wrong-version worker must expose incompatibility: {row}"
    );
    assert_eq!(row["error"]["graph"], serde_json::to_value(&cp.graph)?);
    assert_eq!(cp, failed);
    assert!(!path.join("model.jsonl").exists());
    assert!(
        Receiver::open(path)
            .await?
            .audit()
            .await?
            .attempts
            .is_empty()
    );
    assert_eq!(std::fs::read_dir(path.join("legacy"))?.count(), 0);
    println!(
        "wrong selector, caller control state, changed idempotent input and unregistered worker rejected; structured status {}, zero model/fallback/receiver I/O",
        row["error"]
    );
    host.stop_worker()?;
    host.client.create_thread(Some("schema-mismatch")).await?;
    let mismatched = host
        .client
        .submit_agent(
            "schema-mismatch",
            "schema",
            0,
            "reservation",
            VERSION,
            input(),
        )
        .await?;
    let before = host.checkpoint(&mismatched.run).await?;
    host.start_worker_schema(VERSION, "wrong-schema")?;
    assert_eq!(
        host.until(&mismatched.run, RunStatus::Failed).await?,
        before
    );
    assert_eq!(
        serde_json::to_value(host.client.status(&mismatched.run).await?)?["error"]["kind"],
        "incompatible_definition"
    );
    assert!(!path.join("model.jsonl").exists());
    assert!(
        Receiver::open(path)
            .await?
            .audit()
            .await?
            .attempts
            .is_empty()
    );
    host.stop_worker()?;
    let (run, cp, _, pid) = pending(&mut host).await?;
    let review = cp.interrupt.as_ref().ok_or("missing review")?;
    assert!(matches!(
        host.outsider.status(&run).await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        host.outsider
            .decide(&run, &review.interrupt, review.revision, Decision::Approve)
            .await,
        Err(Error::NotFound)
    ));
    assert_eq!(host.checkpoint(&run).await?, cp);
    assert!(
        Receiver::open(path)
            .await?
            .audit()
            .await?
            .attempts
            .is_empty()
    );
    println!(
        "tenant isolation verified for {} on worker {pid}",
        review.call.id
    );
    host.close().await
}
