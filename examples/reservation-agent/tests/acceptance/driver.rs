use std::{
    path::Path,
    process::{Child, Command},
    time::{Duration, Instant},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub struct Host(Child);
impl Host {
    pub fn launch(dir: &Path, mode: &str) -> Result<Self> {
        let child = Command::new(env!("CARGO_BIN_EXE_reservation-agent"))
            .arg(mode)
            .arg(dir)
            .spawn()?;
        println!("{mode} host pid {}", child.id());
        Ok(Self(child))
    }
    pub async fn gate(&mut self, file: &Path) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if file.exists() {
                return Ok(());
            }
            if let Some(status) = self.0.try_wait()? {
                return Err(format!("host exited {status} before {}", file.display()).into());
            }
            if Instant::now() >= deadline {
                return Err(format!("timed out before {}", file.display()).into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    pub fn kill_and_join(&mut self) -> Result<()> {
        self.0.kill()?;
        let status = self.0.wait()?;
        assert!(!status.success());
        println!("child {} killed and joined ({status})", self.0.id());
        Ok(())
    }
    pub async fn finish(mut self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = self.0.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(format!("host exited {status}").into())
                };
            }
            if Instant::now() >= deadline {
                return Err("host did not finish".into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            if let Err(e) = self.0.kill().and_then(|_| self.0.wait()) {
                eprintln!("child cleanup failed: {e}");
            }
        }
    }
}
