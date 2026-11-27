use super::*;
use std::{
    env,
    future::pending,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub struct HoldReply {
    receiver: OrderReceiver,
    accepted: PathBuf,
}
impl EffectReceiver for HoldReply {
    fn keyed(&self) -> bool {
        self.receiver.keyed()
    }
    async fn dispatch(&self, intent: &Intent) -> StoreResult<ReceiverReply> {
        let reply = self.receiver.dispatch(intent).await?;
        std::fs::write(&self.accepted, b"receiver committed")
            .map_err(|e| RecoveryError::Storage(Box::new(e)))?;
        let _: () = pending().await;
        Ok(reply)
    }
    async fn receipt(&self, key: &str) -> StoreResult<Option<Value>> {
        self.receiver.receipt(key).await
    }
}
pub async fn fixture(
    dir: &Path,
    keyed: bool,
) -> Result<(Arc<SqliteCheckpoints>, OrderReceiver), BoxError> {
    Ok((
        Arc::new(SqliteCheckpoints::open(dir.join("checkpoint.db")).await?),
        OrderReceiver::open(dir.join("receiver.db"), keyed).await?,
    ))
}

pub async fn prepare(dir: &Path, keyed: bool) -> Result<(), BoxError> {
    let (store, orders) = fixture(dir, keyed).await?;
    begin(store.as_ref()).await?;
    let graph = workflow(store.clone(), orders.clone(), Arc::new(orders))?;
    let (run, _) = graph
        .resume_checkpoint(store.clone(), thread(), RunLimits::default())
        .await?;
    assert_eq!(run.wait().await.status, RunStatus::Succeeded);
    let cp = store.resume(&thread(), &graph_version()).await?;
    let next = cp.decide(
        cp.interrupt.as_ref().unwrap(),
        Decision::Edit(json!({"order":"A-104","note":"   hand to concierge "})),
        validate,
    )?;
    store
        .compare_and_swap(&thread(), cp.revision, &next)
        .await?;
    Ok(())
}
pub fn child(dir: &Path, keyed: bool, mode: &str) -> Result<Child, BoxError> {
    Ok(Command::new(env::current_exe()?)
        .args(["--exact", "process_worker", "--ignored", "--nocapture"])
        .env("ORDER_TEST_DIRECTORY", dir)
        .env("ORDER_TEST_MODE", mode)
        .env("ORDER_TEST_KEYED", if keyed { "yes" } else { "no" })
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?)
}
pub async fn wait_accepted(dir: &Path) -> Result<(), BoxError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dir.join("accepted").exists() {
        if Instant::now() > deadline {
            return Err("receiver failed to acknowledge commit at test barrier".into());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Ok(())
}
pub async fn interrupt_process(dir: &Path, keyed: bool, mode: &str) -> Result<(), BoxError> {
    prepare(dir, keyed).await?;
    let mut child = child(dir, keyed, mode)?;
    if let Err(e) = wait_accepted(dir).await {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    if mode == "kill" {
        let (store, orders) = fixture(dir, keyed).await?;
        assert_eq!(orders.audit().await?.mutations, 1);
        assert!(matches!(
            store.load(&thread()).await?.effects[CALL],
            Effect::Dispatched(_)
        ));
        child.kill()?;
        assert!(!child.wait()?.success());
    } else {
        assert!(child.wait()?.success());
    }
    Ok(())
}
pub async fn worker() -> Result<(), BoxError> {
    let dir = PathBuf::from(env::var("ORDER_TEST_DIRECTORY")?);
    let mode = env::var("ORDER_TEST_MODE")?;
    let keyed = env::var("ORDER_TEST_KEYED")? == "yes";
    let (store, orders) = fixture(&dir, keyed).await?;
    if mode == "recover" {
        let cp = store.resume(&thread(), &graph_version()).await?;
        if cp.cancelled || matches!(cp.effects[CALL], Effect::Reconcile(_)) {
            drive_effect(store.as_ref(), &thread(), &graph_version(), CALL, &orders).await?;
        } else {
            let graph = workflow(store.clone(), orders.clone(), Arc::new(orders))?;
            let (run, _) = graph
                .resume_checkpoint(store, thread(), RunLimits::default())
                .await?;
            assert_eq!(run.wait().await.status, RunStatus::Succeeded);
        }
    } else {
        let graph = workflow(
            store.clone(),
            orders.clone(),
            Arc::new(HoldReply {
                receiver: orders,
                accepted: dir.join("accepted"),
            }),
        )?;
        let (run, _) = graph
            .resume_checkpoint(store, thread(), RunLimits::default())
            .await?;
        if mode == "cancel" {
            wait_accepted(&dir).await?;
            run.cancel().await?;
            assert_eq!(
                run.wait().await.status,
                RunStatus::Failed(RunError::Cancelled)
            );
        } else {
            let _ = run.wait().await;
            return Err("held receiver reply unexpectedly returned".into());
        }
    }
    Ok(())
}
