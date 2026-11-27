use ironweave_runtime::*;
use ironweave_sqlite::SqliteCheckpoints;
use order_support::recovery::{OrderReceiver, begin, graph_version, thread, validate, workflow};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{error::Error, path::Path, process::Command, sync::Arc};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct ExitBeforeFinalCheckpoint(SqliteCheckpoints);
impl CheckpointStore for ExitBeforeFinalCheckpoint {
    async fn load(&self, key: &ThreadKey) -> StoreResult<Checkpoint> {
        self.0.load(key).await
    }
    async fn load_revision(&self, key: &ThreadKey, revision: u64) -> StoreResult<Checkpoint> {
        self.0.load_revision(key, revision).await
    }
    async fn compare_and_swap(
        &self,
        key: &ThreadKey,
        revision: u64,
        next: &Checkpoint,
    ) -> StoreResult<()> {
        if next.next.is_empty() {
            std::process::exit(73);
        }
        self.0.compare_and_swap(key, revision, next).await
    }
}
async fn run<S: CheckpointStore + 'static>(
    store: Arc<S>,
    key: &ThreadKey,
    receiver: &OrderReceiver,
) -> Result<RunStatus> {
    let graph = workflow(store.clone(), receiver.clone(), Arc::new(receiver.clone()))?;
    let (run, _) = graph
        .resume_checkpoint(store, key.clone(), RunLimits::default())
        .await?;
    Ok(run.wait().await.status)
}
async fn approve(
    store: &Arc<SqliteCheckpoints>,
    key: &ThreadKey,
    receiver: &OrderReceiver,
) -> Result<()> {
    assert_eq!(
        run(store.clone(), key, receiver).await?,
        RunStatus::Succeeded
    );
    let cp = store.load(key).await?;
    let approved = cp.decide(cp.interrupt.as_ref().unwrap(), Decision::Approve, validate)?;
    store.compare_and_swap(key, cp.revision, &approved).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "spawned by the follow-up crash and restart scenario"]
async fn follow_up_child() -> Result<()> {
    let dir = std::env::var_os("FOLLOW_UP_DIRECTORY").ok_or("missing fixture directory")?;
    let dir = Path::new(&dir);
    let store = SqliteCheckpoints::open(dir.join("checkpoint.db")).await?;
    let receiver = OrderReceiver::open(dir.join("receiver.db"), true).await?;
    if std::env::var_os("FOLLOW_UP_MODE").as_deref() == Some(std::ffi::OsStr::new("crash")) {
        run(
            Arc::new(ExitBeforeFinalCheckpoint(store)),
            &thread(),
            &receiver,
        )
        .await?;
        return Err("checkpoint acknowledged unexpectedly".into());
    }
    assert_eq!(
        run(Arc::new(store), &thread(), &receiver).await?,
        RunStatus::Succeeded
    );
    Ok(())
}

fn child(dir: &Path, mode: &str) -> Result<Option<i32>> {
    Ok(Command::new(std::env::current_exe()?)
        .args(["--exact", "follow_up_child", "--ignored", "--nocapture"])
        .env("FOLLOW_UP_DIRECTORY", dir)
        .env("FOLLOW_UP_MODE", mode)
        .status()?
        .code())
}

#[tokio::test]
async fn follow_up_survives_receiver_commit_before_graph_acknowledgment() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let options = SqliteConnectOptions::new()
        .filename(dir.path().join("receiver.db"))
        .create_if_missing(true);
    let mut legacy = SqliteConnection::connect_with(&options).await?;
    sqlx::raw_sql(
        "CREATE TABLE followups(id INTEGER PRIMARY KEY); INSERT INTO followups(id) VALUES (19);",
    )
    .execute(&mut legacy)
    .await?;
    legacy.close().await?;
    let receiver = OrderReceiver::open(dir.path().join("receiver.db"), true).await?;
    let store = Arc::new(SqliteCheckpoints::open(dir.path().join("checkpoint.db")).await?);
    begin(store.as_ref()).await?;
    approve(&store, &thread(), &receiver).await?;
    assert_eq!(child(dir.path(), "crash")?, Some(73));
    assert_eq!(store.load(&thread()).await?.next, ["follow_up"]);
    assert_eq!(receiver.audit().await?.followups, 2);
    assert_eq!(child(dir.path(), "resume")?, Some(0));
    assert_eq!(receiver.audit().await?.followups, 2);
    let done = store.load(&thread()).await?;
    assert!(done.next.is_empty());
    let another = done.new_turn("support-2", vec!["lookup".into()])?;
    store
        .compare_and_swap(&thread(), done.revision, &another)
        .await?;
    approve(&store, &thread(), &receiver).await?;
    assert_eq!(
        run(store.clone(), &thread(), &receiver).await?,
        RunStatus::Succeeded
    );
    assert_eq!(receiver.audit().await?.followups, 3);
    for key in [
        ThreadKey::new("reference", "other-thread"),
        ThreadKey::new("other-tenant", "support"),
    ] {
        let cp = Checkpoint::new_input(
            key.clone(),
            "support-1",
            graph_version(),
            vec!["lookup".into()],
        );
        store.compare_and_swap(&key, 0, &cp).await?;
        approve(&store, &key, &receiver).await?;
        assert_eq!(
            run(store.clone(), &key, &receiver).await?,
            RunStatus::Succeeded
        );
    }
    assert_eq!(receiver.audit().await?.followups, 5);
    let old = ThreadKey::new("legacy-tenant", "pending-thread");
    let pending = Checkpoint::new_input(
        old.clone(),
        "pre-upgrade",
        graph_version(),
        vec!["follow_up".into()],
    );
    store.compare_and_swap(&old, 0, &pending).await?;
    assert!(
        matches!(run(store.clone(),&old,&receiver).await?, RunStatus::Failed(RunError::Node(reason)) if reason.contains("reconciliation"))
    );
    assert_eq!(store.load(&old).await?.next, ["follow_up"]);
    assert_eq!(receiver.audit().await?.followups, 5);
    let mut legacy = SqliteConnection::connect_with(&options).await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT id FROM followups WHERE operation_key IS NULL")
            .fetch_one(&mut legacy)
            .await?,
        19
    );
    let identified_key = serde_json::json!([
        "legacy-tenant",
        "pending-thread",
        "pre-upgrade",
        "follow_up"
    ])
    .to_string();
    sqlx::query("UPDATE followups SET operation_key=? WHERE id=19")
        .bind(identified_key)
        .execute(&mut legacy)
        .await?;
    legacy.close().await?;
    assert_eq!(run(store, &old, &receiver).await?, RunStatus::Succeeded);
    assert_eq!(receiver.audit().await?.followups, 5);
    println!(
        "Legacy row retained; crash exit 73 after receiver commit; fresh process acknowledged one follow-up; distinct run, thread and tenant each delivered once; ambiguous legacy checkpoint requires reconciliation."
    );
    Ok(())
}
