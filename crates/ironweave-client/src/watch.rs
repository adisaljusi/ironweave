use super::{Error, RemoteClient, RunRecord, RunStatus, check, send, transport};
use futures_core::Stream;
use futures_util::{StreamExt, pin_mut};
use ironweave_sse::Frames;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Deserialize, Serialize)]
pub struct Event {
    pub cursor: u64,
    pub revision: u64,
    pub payload: Value,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Snapshot {
    pub cursor: u64,
    pub status: RunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_reason: Option<String>,
    pub checkpoint: Value,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Update {
    Event(Event),
    Snapshot(Snapshot),
}

impl Update {
    pub fn cursor(&self) -> u64 {
        match self {
            Self::Event(e) => e.cursor,
            Self::Snapshot(s) => s.cursor,
        }
    }
}

#[derive(Deserialize)]
struct Resync {
    error: String,
    snapshot: String,
}

impl RemoteClient {
    async fn resync(&self, run: &str, notice: Resync, cursor: u64) -> Result<Snapshot, Error> {
        let path = ["runs", run, "snapshot"];
        if notice.error != "cursor_expired" || self.url(&path)?.path() != notice.snapshot {
            return Err(Error::Protocol);
        }
        let snapshot: Snapshot = send(self.request(Method::GET, &path)?).await?;
        if snapshot.cursor <= cursor || snapshot.checkpoint["run"] != run {
            return Err(Error::Protocol);
        }
        Ok(snapshot)
    }

    /// Replays strictly after the supplied cursor. Persist each update's cursor
    /// after applying it. A Snapshot replaces local state after a retention gap.
    /// Dropping the stream detaches the observer and leaves the run active.
    pub fn watch<'a>(
        &'a self,
        run: &'a str,
        after: u64,
    ) -> impl Stream<Item = Result<Update, Error>> + 'a {
        async_stream::try_stream! {
            let mut cursor = after;
            let mut failures = 0u32;
            'reconnect: loop {
                let response = self.request(Method::GET, &["runs", run, "events"])?
                    .header("Last-Event-ID", cursor).send().await;
                match response {
                    Ok(response) if response.status() == reqwest::StatusCode::GONE => {
                        let notice = response.json().await.map_err(|_| Error::Protocol)?;
                        let snapshot = self.resync(run, notice, cursor).await?;
                        cursor = snapshot.cursor;
                        yield Update::Snapshot(snapshot);
                        failures = 0;
                        continue;
                    }
                    Ok(response) => {
                        let mut response = check(response)?;
                        let mut frames = Frames::default();
                        loop {
                            match response.chunk().await {
                                Ok(Some(chunk)) => {
                                    for byte in chunk {
                                        let Some(frame) = frames.push(byte).map_err(|_| Error::Protocol)? else { continue };
                                        if frame.event == "resync" {
                                            let notice = serde_json::from_slice(&frame.data).map_err(|_| Error::Protocol)?;
                                            let snapshot = self.resync(run, notice, cursor).await?;
                                            cursor = snapshot.cursor;
                                            yield Update::Snapshot(snapshot);
                                            failures = 0;
                                            continue 'reconnect;
                                        }
                                        let event: Event = serde_json::from_slice(&frame.data).map_err(|_| Error::Protocol)?;
                                        if Some(event.cursor) != cursor.checked_add(1) { Err(Error::Protocol)?; }
                                        cursor = event.cursor;
                                        yield Update::Event(event);
                                        failures = 0;
                                    }
                                }
                                Ok(None) => {
                                    // A clean EOF can also be a proxy disconnect. Only a
                                    // terminal snapshot at this cursor proves the replay is complete.
                                    let snapshot: Snapshot = send(self.request(Method::GET, &["runs", run, "snapshot"])?).await?;
                                    if snapshot.status.is_terminal() && cursor == snapshot.cursor { break 'reconnect; }
                                    if failures >= 3 { Err(Error::Protocol)?; }
                                    break;
                                }
                                Err(e) if failures >= 3 => Err(transport(e))?,
                                Err(_) => break,
                            }
                        }
                    }
                    Err(e) if failures >= 3 => Err(transport(e))?,
                    Err(_) => {}
                }
                failures += 1;
                tokio::time::sleep(Duration::from_millis(100 * u64::from(failures))).await;
            }
        }
    }

    pub async fn await_terminal(&self, run: &str) -> Result<RunRecord, Error> {
        let updates = self.watch(run, 0);
        pin_mut!(updates);
        while let Some(update) = updates.next().await {
            update?;
        }
        self.status(run).await
    }
}
