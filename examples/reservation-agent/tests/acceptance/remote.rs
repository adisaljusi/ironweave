use super::driver::Result;
use ironweave_client::{RemoteClient, RunStatus};
use ironweave_runtime::Checkpoint;
use sqlx::PgPool;
use std::{
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub struct RemoteHost {
    pub client: RemoteClient,
    pub outsider: RemoteClient,
    pub dir: PathBuf,
    dsn: String,
    schema: String,
    admin: PgPool,
    server: Child,
    worker: Option<Child>,
    retired: Option<Child>,
}

fn process(dir: &Path, dsn: &str, mode: &str, version: &str, schema: &str) -> Result<Child> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_reservation-host"));
    if mode == "serve" {
        command.env("RESERVATION_EXTRA_VERSION", "2");
        if dir.join("event-window").exists() {
            command.env(
                "IRONWEAVE_EVENT_WINDOW",
                std::fs::read_to_string(dir.join("event-window"))?,
            );
        }
    }
    let child = command
        .arg(mode)
        .arg(dir)
        .env("IRONWEAVE_DATABASE_URL", dsn)
        .env("RESERVATION_VERSION", version)
        .env("RESERVATION_SCHEMA", schema)
        .env("IRONWEAVE_CREDENTIALS", dir.join("credentials.json"))
        .spawn()?;
    println!("{mode} pid {}", child.id());
    Ok(child)
}

impl RemoteHost {
    pub async fn scenario(
        dir: &Path,
        run: impl AsyncFnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        use futures_util::FutureExt;
        let mut host = Self::launch(dir).await?;
        let result = std::panic::AssertUnwindSafe(run(&mut host))
            .catch_unwind()
            .await;
        host.close().await?;
        match result {
            Ok(outcome) => outcome,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
    pub async fn launch(dir: &Path) -> Result<Self> {
        let url = std::env::var("IRONWEAVE_TEST_POSTGRES_URL")
            .map_err(|_| "set IRONWEAVE_TEST_POSTGRES_URL to a disposable database")?;
        let admin = PgPool::connect(&url).await?;
        let schema = format!(
            "iw_res_{}_{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        );
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&admin)
            .await?;
        let mut url = reqwest::Url::parse(&url)?;
        url.query_pairs_mut()
            .append_pair("options", &format!("-c search_path={schema}"));
        let dsn = url.to_string();
        std::fs::write(
            dir.join("credentials.json"),
            r#"{"a":"warehouse","b":"other"}"#,
        )?;
        let mut server = process(
            dir,
            &dsn,
            "serve",
            reservation_agent::VERSION,
            reservation_agent::SCHEMA,
        )?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let base = loop {
            if let Ok(base) = std::fs::read_to_string(dir.join("endpoint")) {
                if reqwest::get(format!("{base}/ready"))
                    .await
                    .is_ok_and(|r| r.status().is_success())
                {
                    break base;
                }
            }
            if let Some(status) = server.try_wait()? {
                return Err(format!("API exited {status}").into());
            }
            if Instant::now() > deadline {
                return Err("API readiness timed out".into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let client = RemoteClient::new(&base, "a")?;
        let outsider = RemoteClient::new(&base, "b")?;
        Ok(Self {
            client,
            outsider,
            dir: dir.into(),
            dsn,
            schema,
            admin,
            server,
            worker: None,
            retired: None,
        })
    }
    pub fn start_worker(&mut self, version: &str) -> Result<u32> {
        self.start_worker_schema(version, reservation_agent::SCHEMA)
    }
    pub fn start_worker_schema(&mut self, version: &str, schema: &str) -> Result<u32> {
        assert!(self.worker.is_none());
        let worker = process(&self.dir, &self.dsn, "worker", version, schema)?;
        let pid = worker.id();
        self.worker = Some(worker);
        Ok(pid)
    }
    pub fn retain_parked_worker(&mut self) -> Result<()> {
        assert!(self.dir.join("retained-lease").exists());
        self.retired = Some(self.worker.take().ok_or("missing parked worker")?);
        Ok(())
    }
    pub fn stop_worker(&mut self) -> Result<u32> {
        let mut child = self.worker.take().ok_or("missing worker")?;
        let id = child.id();
        child.kill()?;
        let status = child.wait()?;
        assert!(!status.success());
        println!("worker {id} killed and joined ({status})");
        Ok(id)
    }
    pub async fn gate(&mut self, name: &str) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.dir.join(name).exists() {
            if let Some(worker) = &mut self.worker {
                if let Some(status) = worker.try_wait()? {
                    return Err(format!("worker exited {status} before {name}").into());
                }
            }
            if Instant::now() > deadline {
                return Err(format!("worker timed out before {name}").into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }
    /// Release only the specific active lease whose worker has been killed and joined.
    pub async fn crash_active(&mut self, cp: &Checkpoint, expected_pid: u32) -> Result<()> {
        let record = self.client.status(&cp.run).await?;
        assert_eq!(record.status, RunStatus::Running);
        assert_eq!(record.revision, cp.revision);
        assert_eq!(self.stop_worker()?, expected_pid);
        assert_eq!(self.checkpoint(&cp.run).await?, *cp);
        let stmt = format!(
            "UPDATE {}.iw_runs SET expires=clock_timestamp()-interval '1 second' WHERE tenant=$1 AND thread=$2 AND run=$3 AND epoch=$4 AND revision=$5 AND worker=$6 AND status='running'",
            self.schema
        );
        let changed = sqlx::query(&stmt)
            .bind(&cp.owner.tenant)
            .bind(&cp.owner.thread)
            .bind(&cp.run)
            .bind(i64::try_from(record.epoch)?)
            .bind(i64::try_from(cp.revision)?)
            .bind(format!("worker-{expected_pid}"))
            .execute(&self.admin)
            .await?
            .rows_affected();
        assert_eq!(
            changed, 1,
            "expected exactly one killed active worker lease"
        );
        println!(
            "expired joined active worker {expected_pid} lease epoch={} revision={} run={}",
            record.epoch, record.revision, cp.run
        );
        Ok(())
    }
    pub async fn checkpoint(&self, id: &str) -> Result<Checkpoint> {
        let run = self.client.status(id).await?;
        Ok(serde_json::from_value(
            self.client.checkpoint(id, run.revision).await?,
        )?)
    }
    pub async fn until(&self, id: &str, expected: RunStatus) -> Result<Checkpoint> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let row = self.client.status(id).await?;
            if row.status == expected {
                return self.checkpoint(id).await;
            }
            if row.status.is_terminal() || Instant::now() > deadline {
                return Err(format!("run {id} is {:?}, expected {expected:?}", row.status).into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    pub async fn close(mut self) -> Result<()> {
        if self.worker.is_some() {
            self.stop_worker()?;
        }
        if let Some(mut retired) = self.retired.take() {
            retired.kill()?;
            retired.wait()?;
        }
        self.server.kill()?;
        self.server.wait()?;
        sqlx::query(&format!("DROP SCHEMA {} CASCADE", self.schema))
            .execute(&self.admin)
            .await?;
        Ok(())
    }
}
impl Drop for RemoteHost {
    fn drop(&mut self) {
        for child in std::iter::once(&mut self.server)
            .chain(self.worker.as_mut())
            .chain(self.retired.as_mut())
        {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}
