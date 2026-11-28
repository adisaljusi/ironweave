use super::{driver::Result, remote::RemoteHost, worker};
use futures_util::StreamExt;
use ironweave_client::{Error, LiveOutput, RunStatus};
use reservation_agent::FRAGMENT;
use serde_json::Value;
use std::{fs, path::Path, time::Duration};

pub async fn observe_first(host: &RemoteHost, id: &str) -> Result<()> {
    let mut frames = Box::pin(host.client.live_output(id));
    let next = tokio::time::timeout(Duration::from_secs(5), frames.next())
        .await?
        .ok_or("live stream closed before readiness")??;
    let LiveOutput::Ready { run, epoch } = next else {
        panic!("expected live readiness: {next:?}")
    };
    assert_eq!(run, id);
    assert_eq!(host.client.status(id).await?.epoch, epoch);
    fs::write(host.dir.join("release-fragment"), [])?;
    let frame = tokio::time::timeout(Duration::from_secs(8), frames.next())
        .await?
        .ok_or("live stream closed before text")??;
    let LiveOutput::Text {
        run,
        epoch: source,
        attempt,
        output_index,
        content_index,
        delta,
    } = &frame
    else {
        panic!("expected first text: {frame:?}")
    };
    assert_eq!(
        (
            run.as_str(),
            *source,
            *attempt,
            *output_index,
            *content_index,
            delta.as_str()
        ),
        (id, epoch, 1, 0, 0, FRAGMENT)
    );
    assert!(!host.dir.join("complete-model").exists());
    let incomplete = host.checkpoint(id).await?;
    assert_eq!(incomplete.step, 0);
    println!(
        "client pid {} received output readiness epoch {epoch}, then live frame {frame:?}; checkpoint {} remains at step 0",
        std::process::id(),
        incomplete.revision
    );
    if let Some(path) = std::env::var_os("RESERVATION_EVIDENCE_DIR") {
        let path = Path::new(&path);
        fs::create_dir_all(path)?;
        fs::write(path.join("live-frame.txt"), format!("{frame:?}"))?;
    }
    Ok(())
}

async fn raw_frame(response: &mut reqwest::Response, bytes: &mut Vec<u8>) -> Result<Value> {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            while let Some(end) = bytes.windows(2).position(|p| p == b"\n\n") {
                let frame = String::from_utf8(bytes.drain(..end + 2).collect())?;
                assert!(
                    !frame.lines().any(|line| line.starts_with("id:")),
                    "live frame carried durable SSE id: {frame}"
                );
                if let Some(data) = frame.lines().find_map(|line| line.strip_prefix("data:")) {
                    return Ok(serde_json::from_str(data.trim())?);
                }
            }
            bytes.extend_from_slice(&response.chunk().await?.ok_or("live response closed")?);
        }
    })
    .await?
}

pub async fn live() -> Result<()> {
    let dir = tempfile::tempdir()?;
    RemoteHost::scenario(dir.path(), live_scenario).await
}

async fn live_scenario(host: &mut RemoteHost) -> Result<()> {
    let (id, _, pid) = worker::begin(host).await?;
    let base = fs::read_to_string(host.dir.join("endpoint"))?;
    let path = format!("{base}/v1/runs/{id}/output");
    let http = reqwest::Client::new();
    let mut raw = http
        .get(&path)
        .bearer_auth("a")
        .send()
        .await?
        .error_for_status()?;
    let mut buffer = Vec::new();
    let ready = raw_frame(&mut raw, &mut buffer).await?;
    assert_eq!(ready["kind"], "ready");
    assert_eq!(ready["run"], id);
    assert!(matches!(
        Box::pin(host.outsider.live_output(&id)).next().await,
        Some(Err(Error::NotFound))
    ));
    assert_eq!(
        http.get(&path).send().await?.status(),
        reqwest::StatusCode::UNAUTHORIZED
    );
    let mut slow = http
        .get(&path)
        .bearer_auth("a")
        .send()
        .await?
        .error_for_status()?;
    assert_eq!(
        raw_frame(&mut slow, &mut Vec::new()).await?["kind"],
        "ready"
    );
    host.client.create_thread(Some("second-thread")).await?;
    let other = host
        .client
        .submit_agent(
            "second-thread",
            "unrelated",
            0,
            "reservation",
            reservation_agent::VERSION,
            worker::input(),
        )
        .await?;
    let mut isolated = Box::pin(host.client.live_output(&other.run));
    assert!(matches!(isolated.next().await,Some(Ok(LiveOutput::Ready{run,..})) if run==other.run));
    observe_first(host, &id).await?;
    host.client.cancel(&other.run, other.revision).await?;
    let text = raw_frame(&mut raw, &mut buffer).await?;
    assert_eq!(text["delta"], FRAGMENT);
    assert_eq!(text["run"], id);
    let fields = text.as_object().ok_or("malformed live text")?;
    let allowed = [
        "kind",
        "run",
        "epoch",
        "attempt",
        "output_index",
        "content_index",
        "delta",
    ];
    assert_eq!(fields.len(), allowed.len());
    assert!(allowed.iter().all(|field| fields.contains_key(*field)));
    drop(raw);
    fs::write(host.dir.join("complete-model"), [])?;
    let cp = host.until(&id, RunStatus::Paused).await?;
    tokio::time::timeout(Duration::from_secs(6), async {
        while let Some(frame) = isolated.next().await {
            assert!(!matches!(frame?, LiveOutput::Text { .. }));
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await??;
    println!(
        "foreign tenant denied; second run {} observed no text through cancellation",
        other.run
    );
    drop(slow);
    let ledger = reservation_agent::receiver::Receiver::open(&host.dir)
        .await?
        .audit()
        .await?;
    assert!(ledger.attempts.is_empty() && cp.interrupt.is_some());
    println!(
        "worker {pid} parked at review revision {} after viewer detached and second viewer stopped polling; authenticated raw frame {text}, no SSE id",
        cp.revision
    );
    Ok(())
}
