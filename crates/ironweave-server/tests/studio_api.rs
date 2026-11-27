//! Public API and subprocess fixture for the real Studio browser suite.
#[allow(dead_code)]
mod fixture;
use fixture::Service;
use ironweave_eval::{Archive, Dataset, ExactMatch, Example, TargetConfig};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use uuid::Uuid;

async fn prepared() -> (Service, String) {
    let mut s = Service::start().await;
    let archive = Archive::new(s.dir.path().join("experiments"));
    let dataset = Dataset::new(
        "alpha",
        "shipping",
        vec![Example {
            id: "delivery-note".into(),
            input: json!("dock"),
            reference: Some(json!("dock")),
            source: None,
        }],
    )
    .unwrap();
    for (id, correct) in [("baseline", false), ("candidate", true)] {
        let experiment = dataset
            .run(
                id,
                &TargetConfig::new("note", id, json!({})),
                |input| async move { Ok(if correct { input } else { json!("unknown") }) },
                &ExactMatch,
            )
            .await
            .unwrap();
        archive.save(&experiment).unwrap();
    }
    s.post("a", "/v1/threads", json!({"thread":"desk"}))
        .await
        .error_for_status()
        .unwrap();
    let row: Value = s
        .submit("a", json!({"input":{}}))
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let run = row["run"].as_str().unwrap().to_owned();
    s.work();
    s.status(&run, "paused").await;
    (s, run)
}

async fn read(s: &Service, path: &str) -> Value {
    s.get("a", path)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}
const COMPARISON: &str = "/v1/experiments/compare?baseline=baseline&candidate=candidate";

async fn inspect_views(s: &Service, run: &str) {
    let graph = read(s, &format!("/v1/runs/{run}/graph")).await;
    assert!(
        graph["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["id"] == "lookup" && n["edges"] == json!(["review"]))
    );
    let result = read(s, COMPARISON).await;
    assert_eq!(result[0]["example_id"], "delivery-note");
    assert_eq!(result[0]["change"], "improved");
    assert_eq!(result[0]["candidate"]["score"], 100);
}

#[tokio::test]
async fn inspect_pending() {
    let (s, run) = prepared().await;
    let page = s.get("", "/studio").await.error_for_status().unwrap();
    assert!(
        page.text()
            .await
            .unwrap()
            .contains("<title>Ironweave Studio</title>")
    );
    inspect_views(&s, &run).await;
    let path = format!("/v1/runs/{run}");
    let snapshot = read(&s, &format!("{path}/snapshot")).await;
    let review = &snapshot["checkpoint"]["interrupt"];
    assert_eq!(review["call"]["arguments"]["order"], "A-104");
    assert_eq!(review["revision"], snapshot["checkpoint"]["revision"]);
    let trace = read(&s, &format!("{path}/trace")).await;
    assert!(
        trace["spans"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "lookup")
    );
    println!(
        "run={run} graph lookup → review; revision {} pending A-104; lookup span; delivery-note comparison improved to 100",
        review["revision"]
    );
    s.close().await;
}

#[tokio::test]
async fn stale_view() {
    let (s, run) = prepared().await;
    inspect_views(&s, &run).await;
    let absent = Uuid::new_v4();
    for (known, missing) in [
        (
            format!("/v1/runs/{run}/graph"),
            format!("/v1/runs/{absent}/graph"),
        ),
        (
            COMPARISON.into(),
            format!(
                "/v1/experiments/compare?baseline={absent}&candidate={}",
                Uuid::new_v4()
            ),
        ),
    ] {
        let foreign = s.get("b", &known).await;
        let missing_response = s.get("b", &missing).await;
        assert_eq!(foreign.status(), 404);
        assert_eq!(foreign.status(), missing_response.status());
        let body = foreign.text().await.unwrap();
        let other = missing_response.text().await.unwrap();
        assert_eq!(body, other);
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            json!({"error":"not_found"})
        );
        println!("authorized tenant B: {known} => 404 {body}; {missing} => 404 {other}");
    }
    let cp = read(&s, &format!("/v1/runs/{run}/checkpoint")).await;
    let path = format!(
        "/v1/runs/{run}/interrupts/{}/response",
        cp["interrupt"]["interrupt"].as_str().unwrap()
    );
    let body = json!({"expected_revision":cp["revision"],"decision":"Approve"});
    assert_eq!(s.post("a", &path, body.clone()).await.status(), 200);
    assert_eq!(s.post("a", &path, body).await.status(), 409);
    s.status(&run, "completed").await;
    let audit = order_support::recovery::OrderReceiver::open(s.receiver(), true)
        .await
        .unwrap()
        .audit()
        .await
        .unwrap();
    assert_eq!(audit.mutations, 1);
    println!("stale approval = 409; independent receiver mutations = 1");
    s.close().await;
}

/// One isolated schema, HTTP process, worker and receiver per Playwright scenario.
/// Closing stdin retires both processes and drops the schema.
#[tokio::test]
#[ignore = "controlled by studio/tests/fixture.ts"]
async fn browser_service() {
    let (mut s, run) = prepared().await;
    println!("STUDIO_READY {}", json!({"base":s.base,"run":run}));
    std::io::stdout().flush().unwrap();
    for command in std::io::stdin().lock().lines() {
        match command.unwrap().as_str() {
            "expire" => {
                std::fs::write(s.dir.path().join("credentials.json"), r#"{"b":"beta"}"#).unwrap();
                s.restart(1024).await;
                println!("STUDIO_EXPIRED");
            }
            "window" => {
                s.restart(1).await;
                println!("STUDIO_WINDOW");
            }
            "audit" => {
                let audit = order_support::recovery::OrderReceiver::open(s.receiver(), true)
                    .await
                    .unwrap()
                    .audit()
                    .await
                    .unwrap();
                println!(
                    "STUDIO_AUDIT {}",
                    json!({"mutations":audit.mutations,"notes":audit.notes,"followups":audit.followups})
                );
            }
            _ => panic!("unknown fixture command"),
        }
        std::io::stdout().flush().unwrap();
    }
    s.close().await;
}
