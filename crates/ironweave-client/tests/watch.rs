use futures_util::{StreamExt, TryStreamExt, pin_mut};
use ironweave_client::{Error, RemoteClient, Update};
use ironweave_testkit::http::Loopback;
use std::time::Duration;

#[tokio::test]
async fn live_resync_applies_checkpoint_before_resuming() {
    let api = Loopback::bind().await.unwrap();
    let client = RemoteClient::new(
        &format!("http://{}", api.address().unwrap()),
        "local-fixture",
    )
    .unwrap();
    let responder = tokio::spawn(async move {
        let mut events = api.receive().await.unwrap();
        assert_eq!(events.headers["last-event-id"], "3");
        events.start(200, "text/event-stream").await.unwrap();
        events.write(b"id: 4\ndata: {\"cursor\":4,\"revision\":2,\"payload\":{\"kind\":\"paused\"}}\n\nevent: resync\ndata: {\"error\":\"cursor_expired\",\"snapshot\":\"/v1/runs/r/snapshot\"}\n\n").await.unwrap();
        drop(events);
        let mut snapshot = api.receive().await.unwrap();
        assert_eq!(snapshot.request_line, "GET /v1/runs/r/snapshot HTTP/1.1");
        snapshot.start(200, "application/json").await.unwrap();
        snapshot
            .write(br#"{"cursor":8,"status":"running","checkpoint":{"run":"r","marker":123}}"#)
            .await
            .unwrap();
        drop(snapshot);
        let mut replay = api.receive().await.unwrap();
        assert_eq!(replay.headers["last-event-id"], "8");
        replay.start(200, "text/event-stream").await.unwrap();
        replay.write(b"id: 9\ndata: {\"cursor\":9,\"revision\":3,\"payload\":{\"kind\":\"completed\"}}\n\n").await.unwrap();
        drop(replay);
        let mut final_snapshot = api.receive().await.unwrap();
        final_snapshot.start(200, "application/json").await.unwrap();
        final_snapshot
            .write(br#"{"cursor":9,"status":"completed","checkpoint":{"run":"r"}}"#)
            .await
            .unwrap();
    });
    let updates: Vec<Update> = client.watch("r", 3).try_collect().await.unwrap();
    assert_eq!(
        updates.iter().map(Update::cursor).collect::<Vec<_>>(),
        [4, 8, 9]
    );
    assert!(matches!(&updates[1], Update::Snapshot(s) if s.checkpoint["marker"] == 123));
    responder.await.unwrap();
}

#[tokio::test]
async fn server_locations_cannot_forward_the_credential() {
    let outsider = Loopback::bind().await.unwrap();
    let location = format!("http://{}/other", outsider.address().unwrap());
    let api = Loopback::bind().await.unwrap();
    let client = RemoteClient::new(
        &format!("http://{}", api.address().unwrap()),
        "local-fixture",
    )
    .unwrap();
    let responder = tokio::spawn(async move {
        let mut redirect = api.receive().await.unwrap();
        redirect.write(format!("HTTP/1.1 307 Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        drop(redirect);
        for unsafe_path in [location.as_str(), "/v1/runs/other/snapshot"] {
            let mut gone = api.receive().await.unwrap();
            gone.start(410, "application/json").await.unwrap();
            gone.write(
                serde_json::json!({"error":"cursor_expired","snapshot":unsafe_path})
                    .to_string()
                    .as_bytes(),
            )
            .await
            .unwrap();
        }
    });
    assert!(matches!(client.status("r").await, Err(Error::Http(307))));
    for _ in 0..2 {
        let stream = client.watch("r", 0);
        pin_mut!(stream);
        assert!(matches!(stream.next().await, Some(Err(Error::Protocol))));
    }
    responder.await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(100), outsider.receive())
            .await
            .is_err()
    );
}
