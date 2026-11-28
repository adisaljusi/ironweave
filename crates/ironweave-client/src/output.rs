//! An opt-in subscription to tentative worker text. Committed history uses `watch`.
use super::{Error, RemoteClient, check, transport};
use futures_core::Stream;
use ironweave_sse::Frames;
use reqwest::Method;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveOutput {
    /// The server captured the current head. Frames published earlier are outside this subscription.
    Ready { run: String, epoch: u64 },
    Text {
        run: String,
        epoch: u64,
        attempt: u64,
        output_index: u64,
        content_index: u64,
        delta: String,
    },
    /// Discard accumulated tentative text, including text from any superseded worker.
    Gap { run: String, epoch: u64 },
}

impl LiveOutput {
    fn receive(
        frame: ironweave_sse::Frame,
        run: &str,
        epoch: &mut Option<u64>,
    ) -> Result<Self, Error> {
        if frame.event != "output" {
            return Err(Error::Protocol);
        }
        let next: Self = serde_json::from_slice(&frame.data).map_err(|_| Error::Protocol)?;
        match &next {
            Self::Ready {
                run: owner,
                epoch: current,
            } if owner == run && epoch.is_none() => {
                *epoch = Some(*current);
            }
            Self::Gap {
                run: owner,
                epoch: current,
            } if owner == run && epoch.is_some_and(|previous| *current >= previous) => {
                *epoch = Some(*current);
            }
            Self::Text {
                run: owner,
                epoch: current,
                delta,
                ..
            } if owner == run && *epoch == Some(*current) && delta.len() <= 4096 => {}
            _ => return Err(Error::Protocol),
        }
        Ok(next)
    }
}

impl RemoteClient {
    /// Subscribe from the live head. Detaching leaves the run active. Reattach explicitly
    /// after disconnect and use the durable stream or checkpoint to recover committed text.
    pub fn live_output<'a>(
        &'a self,
        run: &'a str,
    ) -> impl Stream<Item = Result<LiveOutput, Error>> + 'a {
        async_stream::try_stream! {
            let request = self.request(Method::GET, &["runs", run, "output"])?;
            let mut response = check(request.send().await.map_err(transport)?)?;
            let mut frames = Frames::default();
            let mut epoch = None;
            loop {
                match response.chunk().await {
                    Ok(Some(chunk)) => {
                        for byte in chunk {
                            if let Some(frame) = frames.push(byte).map_err(|_| Error::Protocol)? {
                                yield LiveOutput::receive(frame, run, &mut epoch)?;
                            }
                        }
                    }
                    Ok(None) => {
                        let current = epoch.ok_or(Error::Protocol)?;
                        // A closed proxy connection can also look like a clean end of stream.
                        match self.status(run).await {
                            Ok(row) if row.status.is_terminal() => {}
                            Ok(_) => yield LiveOutput::Gap { run: run.into(), epoch: current },
                            Err(error) => {
                                yield LiveOutput::Gap { run: run.into(), epoch: current };
                                Err(error)?;
                            }
                        }
                        break;
                    }
                    Err(error) => {
                        if let Some(current) = epoch {
                            yield LiveOutput::Gap { run: run.into(), epoch: current };
                        }
                        Err(transport(error))?;
                    }
                }
            }
        }
    }
}
