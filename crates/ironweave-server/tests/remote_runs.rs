mod fixture;
mod parked;
use fixture::Service;
use reqwest::Response;
use serde_json::{Value, json};
use std::{
    io::Write,
    net::TcpStream,
    time::{Duration, Instant},
};

async fn value(r: Response) -> Value {
    r.error_for_status().unwrap().json().await.unwrap()
}

async fn replay(mut response: Response, until: &str) -> Vec<Value> {
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    tokio::time::timeout(Duration::from_secs(12), async {
        let mut buffer = Vec::new();
        let mut events = Vec::new();
        while let Some(chunk) = response.chunk().await.unwrap() {
            buffer.extend(chunk);
            while let Some(end) = buffer.windows(2).position(|w| w == b"\n\n") {
                let frame = String::from_utf8(buffer.drain(..end + 2).collect()).unwrap();
                let Some(line) = frame.lines().find_map(|l| l.strip_prefix("data: ")) else {
                    continue;
                };
                let event: Value = serde_json::from_str(line).unwrap();
                let cursor = event["cursor"].as_i64().unwrap();
                assert!(frame.lines().any(|l| l == format!("id: {cursor}")));
                let done = event["payload"]["kind"] == until;
                events.push(event);
                if done {
                    return events;
                }
            }
        }
        panic!("stream ended before {until}")
    })
    .await
    .expect("SSE deadline")
}

#[tokio::test]
async fn lost_reply_and_resume() {
    let mut s = Service::start().await;
    assert_eq!(s.get("", "/health").await.status(), 200);
    assert_eq!(
        s.post("a", "/v1/threads", json!({"thread":"desk"}))
            .await
            .status(),
        201
    );
    assert_eq!(
        value(s.get("a", "/v1/threads/desk").await).await["revision"],
        0
    );
    let body = json!({"input":{"question":"change the delivery note"}});
    // Never read the POST reply. The independent run list is the commit barrier.
    let mut socket = TcpStream::connect(s.base.trim_start_matches("http://")).unwrap();
    let raw = body.to_string();
    write!(socket,"POST /v1/threads/desk/runs HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer a\r\nContent-Type: application/json\r\nIdempotency-Key: request-1\r\nContent-Length: {}\r\n\r\n{raw}",raw.len()).unwrap();
    let run = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let runs = value(s.get("a", "/v1/threads/desk/runs").await).await;
            if let Some(id) = runs[0]["run"].as_str() {
                break id.to_string();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    drop(socket);
    assert_eq!(value(s.submit("a", body.clone()).await).await["run"], run);
    let path = format!("/v1/runs/{run}");
    let queued = replay(s.get("a", &format!("{path}/events")).await, "queued").await;
    assert_eq!(queued[0]["cursor"], 1);
    s.work();
    let paused = s.status(&run, "paused").await;
    s.restart(1024).await;
    let replayed = replay(
        s.client
            .get(format!("{}{path}/events", s.base))
            .bearer_auth("a")
            .header("Last-Event-ID", "1")
            .send()
            .await
            .unwrap(),
        "paused",
    )
    .await;
    assert!(
        replayed
            .iter()
            .enumerate()
            .all(|(i, e)| e["cursor"] == i + 2)
    );
    assert_eq!(
        replayed
            .iter()
            .filter(|e| e["payload"]["kind"] == "paused")
            .count(),
        1
    );
    let cp = value(s.get("a", &format!("{path}/checkpoint")).await).await;
    assert_eq!(cp["interrupt"]["call"]["arguments"]["order"], "A-104");
    let edit = json!({"expected_revision":paused["revision"],"decision":{"Edit":{"order":"A-104","note":"side entrance"}}});
    let url = format!(
        "{path}/interrupts/{}/response",
        cp["interrupt"]["interrupt"].as_str().unwrap()
    );
    assert_eq!(s.post("a", &url, edit.clone()).await.status(), 200);
    assert_eq!(s.post("a", &url, edit).await.status(), 409);
    let final_row = s.status(&run, "completed").await;
    assert_eq!(value(s.submit("a", body).await).await, final_row);
    let cp = value(s.get("a", &format!("{path}/checkpoint")).await).await;
    assert_eq!(cp["effects"]["change-1"]["Receipt"]["result"]["version"], 2);
    let ledger = order_support::recovery::OrderReceiver::open(s.receiver(), true)
        .await
        .unwrap()
        .audit()
        .await
        .unwrap();
    assert_eq!(
        (ledger.mutations, ledger.notes, ledger.followups),
        (1, vec!["side entrance".to_string()], 1)
    );
    let trace = value(s.get("a", &format!("{path}/trace")).await).await;
    assert!(
        trace["spans"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["kind"] == "node" && v["name"] == "change")
    );
    let spans = trace["spans"].as_array().unwrap();
    let ids: std::collections::BTreeSet<_> = spans
        .iter()
        .map(|span| span["span_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), spans.len());
    assert!(
        ids.iter()
            .all(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()))
    );
    assert!(
        spans
            .iter()
            .filter_map(|span| span["parent_span_id"].as_str())
            .all(|id| ids.contains(id))
    );
    let graph = value(s.get("a", &format!("{path}/graph")).await).await;
    assert!(
        graph["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == "lookup" && v["edges"] == json!(["review"]))
    );
    s.restart(2).await;
    let expired = s.get("a", &format!("{path}/events?after=1")).await;
    assert_eq!(expired.status(), 410);
    let link: Value = expired.json().await.unwrap();
    let snap = value(s.get("a", link["snapshot"].as_str().unwrap()).await).await;
    assert_eq!(snap["checkpoint"], cp);
    assert_eq!(snap["status"], "completed");
    assert_eq!(
        s.get("a", &format!("{path}/events?after={}", snap["cursor"]))
            .await
            .text()
            .await
            .unwrap(),
        ""
    );
    println!(
        "run={run} reply lost after commit, restart replayed {} committed events, one reviewed mutation, final revision={}, snapshot cursor={}",
        replayed.len(),
        cp["revision"],
        snap["cursor"]
    );
    s.close().await
}

#[tokio::test]
async fn cross_tenant_denied() {
    let mut s = Service::start().await;
    s.post("a", "/v1/threads", json!({"thread":"desk"}))
        .await
        .error_for_status()
        .unwrap();
    let private = json!({"input":{"question":"private delivery question"}});
    let row = value(s.submit("a", private.clone()).await).await;
    let run = row["run"].as_str().unwrap();
    assert_eq!(
        s.submit("a", json!({"input":{"question":"other"}}))
            .await
            .status(),
        409
    );
    s.work();
    let paused = s.status(run, "paused").await;
    let run_path = format!("/v1/runs/{run}");
    let memory = "/v1/threads/desk/memory/note";
    assert_eq!(
        s.client
            .put(format!("{}{memory}", s.base))
            .bearer_auth("a")
            .json(&json!("private memo"))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(value(s.get("a", memory).await).await, "private memo");
    for suffix in [
        "",
        "/checkpoint",
        "/checkpoint?revision=1",
        "/snapshot",
        "/events",
        "/trace",
        "/graph",
    ] {
        let known = s.get("b", &format!("{run_path}{suffix}")).await;
        let absent = s.get("b", &format!("/v1/runs/unknown{suffix}")).await;
        assert_eq!(
            (known.status().as_u16(), absent.status().as_u16()),
            (404, 404)
        );
        assert_eq!(known.text().await.unwrap(), absent.text().await.unwrap());
    }
    for suffix in ["", "/runs", "/memory/note"] {
        let known = s.get("b", &format!("/v1/threads/desk{suffix}")).await;
        let absent = s.get("b", &format!("/v1/threads/absent{suffix}")).await;
        assert_eq!(
            (known.status().as_u16(), absent.status().as_u16()),
            (404, 404)
        );
        assert_eq!(known.text().await.unwrap(), absent.text().await.unwrap());
    }
    let decide = "/interrupts/review-order/response";
    let choice = json!({"expected_revision":paused["revision"],"decision":"Approve"});
    for (endpoint, body) in [
        (decide, choice.clone()),
        ("/cancel", json!({"expected_revision":paused["revision"]})),
    ] {
        let known = s
            .post("b", &format!("{run_path}{endpoint}"), body.clone())
            .await;
        let absent = s
            .post("b", &format!("/v1/runs/unknown{endpoint}"), body)
            .await;
        assert_eq!(
            (known.status().as_u16(), absent.status().as_u16()),
            (404, 404)
        );
        assert_eq!(known.text().await.unwrap(), absent.text().await.unwrap());
    }
    assert_eq!(s.get("invalid", &run_path).await.status(), 401);
    assert_eq!(value(s.get("a", &run_path).await).await, paused);
    assert_eq!(
        s.post(
            "a",
            &format!("{run_path}{decide}"),
            json!({"expected_revision":1,"decision":"Approve"})
        )
        .await
        .status(),
        409
    );
    assert_eq!(
        s.post("a", &format!("{run_path}{decide}"), choice)
            .await
            .status(),
        200
    );
    s.status(run, "completed").await;
    s.stop_worker();
    // A host workload blocks inside a real graph child until the worker sees revocation.
    s.post("b", "/v1/threads", json!({"thread":"desk"}))
        .await
        .error_for_status()
        .unwrap();
    let foreign = value(s.submit("b", private).await).await;
    assert_ne!(foreign["run"], run);
    let child = s.start_parked();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !s.dir.path().join("started").exists() {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let path = format!("/v1/runs/{}", foreign["run"].as_str().unwrap());
    let active = value(s.get("b", &path).await).await;
    s.post(
        "b",
        &format!("{path}/cancel"),
        json!({"expected_revision":active["revision"]}),
    )
    .await
    .error_for_status()
    .unwrap();
    child.finish().await;
    assert!(s.dir.path().join("joined").exists());
    let cp = value(s.get("b", &format!("{path}/checkpoint")).await).await;
    assert_eq!(cp["cancelled"], true);
    assert_eq!(value(s.get("b", &path).await).await["status"], "cancelled");
    println!(
        "foreign/absent replies matched across protected reads and writes; stale decision rejected; fenced worker dropped and joined its active child"
    );
    s.close().await
}
