use ironweave_client::{RemoteClient, RunRecord};
use order_support::recovery::{Ledger, OrderReceiver};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Output},
    sync::OnceLock,
    time::Duration,
};
use uuid::Uuid;

// CARGO_BIN_EXE only covers this package's binaries. Ask Cargo for the server's
// executable so a clean checkout and a custom target directory both work.
fn server_binary() -> &'static PathBuf {
    static SERVER: OnceLock<PathBuf> = OnceLock::new();
    SERVER.get_or_init(|| {
        let build = Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "-p",
                "ironweave-server",
                "--message-format=json-render-diagnostics",
            ])
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        String::from_utf8(build.stdout)
            .unwrap()
            .lines()
            .filter_map(|s| serde_json::from_str::<Value>(s).ok())
            .find(|v| v["target"]["name"] == "ironweave-server" && v["executable"].is_string())
            .and_then(|v| v["executable"].as_str().map(PathBuf::from))
            .unwrap()
    })
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}
pub struct Service {
    pub sdk: RemoteClient,
    pub dir: tempfile::TempDir,
    base: String,
    token: String,
    admin: PgPool,
    schema: String,
    processes: Vec<Process>,
}
impl Service {
    pub async fn start() -> Self {
        Self::with_window(1024).await
    }
    pub async fn with_window(window: u32) -> Self {
        let binary = server_binary();
        let url = std::env::var("IRONWEAVE_TEST_POSTGRES_URL")
            .expect("set IRONWEAVE_TEST_POSTGRES_URL to a disposable PostgreSQL database");
        let admin = PgPool::connect(&url).await.unwrap();
        let schema = format!("iw_cli_{}", Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&admin)
            .await
            .unwrap();
        let mut dsn = reqwest::Url::parse(&url).unwrap();
        dsn.query_pairs_mut()
            .append_pair("options", &format!("-c search_path={schema}"));
        let dir = tempfile::tempdir().unwrap();
        let token = format!("fixture-{}", Uuid::new_v4());
        let credentials = dir.path().join("credentials.json");
        std::fs::write(&credentials, json!({&token:"alpha"}).to_string()).unwrap();
        std::fs::write(dir.path().join("token"), format!("{token}\n")).unwrap();
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let base = format!("http://{addr}");
        let spawn = |mode: &str| {
            Process(
                Command::new(binary)
                    .arg(mode)
                    .env("IRONWEAVE_DATABASE_URL", dsn.as_str())
                    .env("IRONWEAVE_BIND", addr.to_string())
                    .env("IRONWEAVE_CREDENTIALS", &credentials)
                    .env("IRONWEAVE_EVENT_WINDOW", window.to_string())
                    .env("IRONWEAVE_DATA_DIR", dir.path())
                    .spawn()
                    .unwrap(),
            )
        };
        let api = spawn("serve");
        tokio::time::timeout(Duration::from_secs(12), async {
            while !reqwest::get(format!("{base}/ready"))
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("API readiness");
        let worker = spawn("worker");
        Self {
            sdk: RemoteClient::new(&base, &token).unwrap(),
            processes: vec![api, worker],
            dir,
            base,
            token,
            admin,
            schema,
        }
    }
    pub fn cli(&self, args: &[&str]) -> Output {
        let result = Command::new(env!("CARGO_BIN_EXE_ironweave"))
            .arg("run")
            .args(args)
            .env("IRONWEAVE_URL", &self.base)
            .env_remove("IRONWEAVE_TOKEN")
            .env("IRONWEAVE_TOKEN_FILE", self.dir.path().join("token"))
            .output()
            .unwrap();
        for output in [&result.stdout, &result.stderr] {
            assert!(
                !String::from_utf8_lossy(output).contains(&self.token),
                "credential disclosed"
            );
        }
        result
    }
    pub fn ok(&self, args: &[&str]) -> Value {
        let output = self.cli(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
    pub async fn paused(&self, run: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let row = self.ok(&["status", run]);
                if row["status"] == "paused" {
                    return row;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("run must reach review")
    }
    pub async fn terminal(&self, run: &str) -> RunRecord {
        tokio::time::timeout(Duration::from_secs(20), self.sdk.await_terminal(run))
            .await
            .unwrap()
            .unwrap()
    }
    pub async fn audit(&self) -> Ledger {
        OrderReceiver::open(self.dir.path().join("616c706861.db"), true)
            .await
            .unwrap()
            .audit()
            .await
            .unwrap()
    }
    pub async fn close(mut self) {
        self.processes.clear();
        sqlx::query(&format!("DROP SCHEMA {} CASCADE", self.schema))
            .execute(&self.admin)
            .await
            .unwrap();
    }
}
