use reqwest::{Client, Response};
use serde_json::Value;
use sqlx::PgPool;
use std::{
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub struct Service {
    pub client: Client,
    pub base: String,
    schema: String,
    admin: PgPool,
    pub dir: tempfile::TempDir,
    dsn: String,
    server: Option<Child>,
    worker: Option<Child>,
}
impl Service {
    pub async fn start() -> Self {
        let url = std::env::var("IRONWEAVE_TEST_POSTGRES_URL")
            .expect("set IRONWEAVE_TEST_POSTGRES_URL to a disposable database");
        let admin = PgPool::connect(&url).await.unwrap();
        let schema = format!("iw_remote_{}", Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&admin)
            .await
            .unwrap();
        let mut dsn = reqwest::Url::parse(&url).unwrap();
        dsn.query_pairs_mut()
            .append_pair("options", &format!("-c search_path={schema}"));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("credentials.json"),
            r#"{"a":"alpha","b":"beta"}"#,
        )
        .unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut s = Self {
            client: Client::new(),
            base: format!("http://127.0.0.1:{port}"),
            schema,
            admin,
            dir,
            dsn: dsn.to_string(),
            server: None,
            worker: None,
        };
        s.restart(1024).await;
        s
    }
    fn process(&self, mode: &str, window: usize) -> Child {
        Command::new(env!("CARGO_BIN_EXE_ironweave-server"))
            .arg(mode)
            .env("IRONWEAVE_DATABASE_URL", &self.dsn)
            .env("IRONWEAVE_BIND", self.base.trim_start_matches("http://"))
            .env(
                "IRONWEAVE_CREDENTIALS",
                self.dir.path().join("credentials.json"),
            )
            .env("IRONWEAVE_DATA_DIR", self.dir.path())
            .env("IRONWEAVE_EVENT_WINDOW", window.to_string())
            .spawn()
            .unwrap()
    }
    pub async fn restart(&mut self, window: usize) {
        stop(&mut self.server);
        self.server = Some(self.process("serve", window));
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if self
                .client
                .get(format!("{}/ready", self.base))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                break;
            }
            assert!(
                self.server.as_mut().unwrap().try_wait().unwrap().is_none(),
                "server exited before readiness"
            );
            assert!(Instant::now() < deadline, "server unavailable");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
    pub fn work(&mut self) {
        self.worker = Some(self.process("worker", 1024))
    }
    pub async fn post(&self, token: &str, path: &str, body: Value) -> Response {
        self.client
            .post(format!("{}{path}", self.base))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .unwrap()
    }
    pub async fn get(&self, token: &str, path: &str) -> Response {
        self.client
            .get(format!("{}{path}", self.base))
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
    }
    pub async fn submit(&self, token: &str, body: Value) -> Response {
        self.client
            .post(format!("{}/v1/threads/desk/runs", self.base))
            .bearer_auth(token)
            .header("Idempotency-Key", "request-1")
            .json(&body)
            .send()
            .await
            .unwrap()
    }
    pub async fn status(&self, run: &str, want: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let row: Value = self
                .get("a", &format!("/v1/runs/{run}"))
                .await
                .json()
                .await
                .unwrap();
            if row["status"] == want {
                return row;
            }
            assert!(Instant::now() < deadline, "wanted {want}, got {row}");
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
    pub fn receiver(&self) -> PathBuf {
        self.dir.path().join("616c706861.db")
    }
    pub async fn close(mut self) {
        stop(&mut self.server);
        stop(&mut self.worker);
        sqlx::query(&format!("DROP SCHEMA {} CASCADE", self.schema))
            .execute(&self.admin)
            .await
            .unwrap();
    }
}
fn stop(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        c.wait().unwrap();
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        stop(&mut self.server);
        stop(&mut self.worker);
    }
}
pub struct ChildWorker(Option<Child>);
impl ChildWorker {
    pub async fn finish(mut self) {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            if let Some(status) = self.0.as_mut().unwrap().try_wait().unwrap() {
                assert!(status.success());
                self.0.take();
                return;
            }
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}
impl Drop for ChildWorker {
    fn drop(&mut self) {
        stop(&mut self.0)
    }
}
impl Service {
    pub fn stop_worker(&mut self) {
        stop(&mut self.worker);
    }
    pub fn start_parked(&self) -> ChildWorker {
        ChildWorker(Some(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "parked::worker_process",
                    "--ignored",
                    "--nocapture",
                ])
                .env("IW_WORKER_DSN", &self.dsn)
                .env("IW_WORKER_DIR", self.dir.path())
                .spawn()
                .unwrap(),
        ))
    }
}
