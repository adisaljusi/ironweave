mod fixture;
use fixture::Service;
use ironweave_client::RunStatus;
use serde_json::json;

#[tokio::test]
async fn sdk_then_cli() {
    let service = Service::start().await;
    let thread = service.sdk.create_thread(None).await.unwrap().thread;
    let run = service
        .sdk
        .submit(&thread, "request-1", 0, json!({}))
        .await
        .unwrap()
        .run;
    let paused = service.paused(&run).await;
    let interrupt = paused["interrupt"]["interrupt"].as_str().unwrap();
    assert_eq!(paused["interrupt"]["call"]["arguments"]["order"], "A-104");
    let revision = paused["revision"].to_string();
    let decision = service.ok(&[
        "approve",
        &run,
        "--interrupt",
        interrupt,
        "--revision",
        &revision,
    ]);
    assert_eq!(decision["run"], run);
    let final_record = service.terminal(&run).await;
    let status = service.ok(&["status", &run]);
    assert_eq!(final_record.status, RunStatus::Completed);
    assert_eq!(status["run"], final_record.run);
    assert_eq!(status["status"], "completed");
    assert_eq!(service.audit().await.mutations, 1);
    println!(
        "CLI status before approval: {paused}\nCLI approve: {decision}\nCLI terminal status: {status}"
    );
    println!("SDK and CLI agreed on run {run}, status completed, receiver mutations 1");
    service.close().await;
}

#[tokio::test]
async fn invalid_decision() {
    let service = Service::with_window(2).await;
    let submit = ["submit", "--key", "edit-order"];
    let submitted = service.ok(&submit);
    let run = submitted["run"].as_str().unwrap();
    assert_eq!(service.ok(&submit)["run"], run);
    let conflict = service.cli(&[
        "submit",
        "--key",
        "edit-order",
        "--input",
        r#"{"changed":true}"#,
    ]);
    assert_eq!(conflict.status.code(), Some(6));
    let paused = service.paused(run).await;
    let id = paused["interrupt"]["interrupt"].as_str().unwrap();
    let rev = paused["revision"].to_string();
    let edit = |args| {
        service.cli(&[
            "edit",
            run,
            "--interrupt",
            id,
            "--revision",
            &rev,
            "--args",
            args,
        ])
    };
    let invalid = edit(r#"{"order":"A-104","note":""}"#);
    assert_eq!(invalid.status.code(), Some(3));
    assert!(invalid.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&invalid.stderr).unwrap(),
        json!({"error":"invalid_request"})
    );
    assert_eq!(
        service.ok(&["status", run])["interrupt"],
        paused["interrupt"]
    );
    assert_eq!(service.audit().await.mutations, 0);
    let corrected = r#"{"order":"A-104","note":"side entrance"}"#;
    let valid = edit(corrected);
    assert!(valid.status.success());
    let replay = edit(corrected);
    assert_eq!(replay.status.code(), Some(6));
    assert!(replay.stdout.is_empty());
    assert_eq!(service.terminal(run).await.status, RunStatus::Completed);
    println!(
        "CLI invalid edit: {}CLI corrected edit: {}CLI replay: {}",
        String::from_utf8_lossy(&invalid.stderr),
        String::from_utf8_lossy(&valid.stdout),
        String::from_utf8_lossy(&replay.stderr)
    );
    let ledger = service.audit().await;
    assert_eq!(
        (ledger.mutations, ledger.notes),
        (1, vec!["side entrance".to_string()])
    );

    // An expired cursor replaces local state. Restarting from the cursor
    // written after that snapshot produces no duplicate terminal update.
    let file = service.dir.path().join("cursor.json");
    let watch = ["watch", run, "--cursor-file", file.to_str().unwrap()];
    let snapshot = service.ok(&watch);
    assert_eq!(snapshot["type"], "snapshot");
    assert_eq!(snapshot["status"], "completed");
    assert_eq!(snapshot["checkpoint"]["run"], run);
    assert!(snapshot["cursor"].as_u64().unwrap() > 2);
    let resumed = service.cli(&watch);
    assert!(resumed.status.success() && resumed.stdout.is_empty());
    println!(
        "run={run} invalid edit exit=3, pending approval preserved, corrected edit exit=0, replay exit=6, receiver mutations=1; applied snapshot cursor={}, resumed without duplicates",
        snapshot["cursor"]
    );
    service.close().await;
}

#[tokio::test]
async fn reject_and_cancel_before_dispatch() {
    let service = Service::start().await;
    let thread = service
        .sdk
        .create_thread(Some("support"))
        .await
        .unwrap()
        .thread;
    let submitted = service.ok(&["submit", "--key", "first", "--thread", &thread]);
    let run = submitted["run"].as_str().unwrap();
    let paused = service.paused(run).await;
    let row = service.ok(&[
        "reject",
        run,
        "--interrupt",
        paused["interrupt"]["interrupt"].as_str().unwrap(),
        "--revision",
        &paused["revision"].to_string(),
        "--reason",
        "withdrawn",
    ]);
    assert_eq!(row["run"], run);
    let done = service.terminal(run).await;
    let checkpoint = service.sdk.checkpoint(run, done.revision).await.unwrap();
    assert_eq!(checkpoint["completed"]["change-1"]["rejected"], "withdrawn");

    let next = service.ok(&[
        "submit",
        "--key",
        "second",
        "--thread",
        &thread,
        "--revision",
        &done.revision.to_string(),
    ]);
    let run = next["run"].as_str().unwrap();
    let paused = service.paused(run).await;
    service.ok(&["cancel", run, "--revision", &paused["revision"].to_string()]);
    assert_eq!(service.terminal(run).await.status, RunStatus::Cancelled);
    assert_eq!(service.audit().await.mutations, 0);
    service.close().await;
}
