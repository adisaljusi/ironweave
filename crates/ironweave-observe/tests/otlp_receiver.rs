#![cfg(feature = "otlp")]
use ironweave_observe::*;
use ironweave_runtime::{GraphBuilder, NodeOutput, RunIdentity, RunLimits, State};
use ironweave_testkit::http::Loopback;
use serde_json::{Value, json};
use std::{num::NonZeroUsize, time::Duration};

#[tokio::test]
async fn otlp_collector_receives_local_span_ids() {
    let server = Loopback::bind().await.unwrap();
    let endpoint = format!("http://{}/v1/traces", server.address().unwrap());
    let exporter = OtlpHttp::new(&endpoint, None).unwrap();
    let capacity = NonZeroUsize::new(8).unwrap();
    let mut collector = Collector::new("tenant", capacity, vec![])
        .with_exporter(exporter.queue(capacity, Duration::from_secs(3)));
    let (sink, source) = collector.channel(capacity);
    let mut graph = GraphBuilder::<u64>::new("observed", "v1");
    graph.diagnostics(sink);
    graph
        .node("lookup", [], |node| async move {
            node.progress
                .emit(json!({"credential":"private-fixture-49"}));
            Ok(NodeOutput::route([]))
        })
        .unwrap();
    let (run, _) = graph.compile("lookup").unwrap().start(
        RunIdentity {
            run: "r".into(),
            thread: "t".into(),
            parent: None,
        },
        State::new(),
        RunLimits::default(),
    );
    let receiver = async {
        let mut wire = vec![];
        for _ in 0..3 {
            let mut request = server.receive().await.unwrap();
            assert_eq!(request.request_line, "POST /v1/traces HTTP/1.1");
            assert_eq!(request.headers["content-type"], "application/json");
            assert!(!String::from_utf8_lossy(&request.body).contains("private-fixture-49"));
            let envelope: Value = serde_json::from_slice(&request.body).unwrap();
            let span = &envelope["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
            assert_eq!(span["status"]["code"], 1);
            for (field, len) in [("traceId", 32), ("spanId", 16)] {
                let id = span[field].as_str().unwrap();
                assert_eq!(id.len(), len);
                assert!(id.bytes().all(|c| c.is_ascii_hexdigit()));
            }
            let start: u64 = span["startTimeUnixNano"].as_str().unwrap().parse().unwrap();
            let end: u64 = span["endTimeUnixNano"].as_str().unwrap().parse().unwrap();
            assert!(end >= start);
            assert!(
                span["attributes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["key"] == "ironweave.run.id"
                        && item["value"]["stringValue"] == "r")
            );
            println!("OTLP {}", String::from_utf8(request.body.clone()).unwrap());
            wire.push((
                span["traceId"].clone(),
                span["spanId"].clone(),
                span["parentSpanId"].clone(),
            ));
            request.start(200, "application/json").await.unwrap();
            request.write(b"{}").await.unwrap();
        }
        wire
    };
    let (_, (), wire) = tokio::join!(run.wait(), collector.collect(source), receiver);
    assert_eq!(collector.finish_export().await.unwrap().delivered, 3);
    assert_eq!(
        wire,
        collector
            .spans()
            .iter()
            .map(|s| (json!(s.trace_id), json!(s.span_id), json!(s.parent_span_id)))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn rejected_exports_hide_credentials_and_receiver_messages() {
    let private = "private-fixture-49";
    let server = Loopback::bind().await.unwrap();
    let endpoint = format!("http://{}/v1/traces", server.address().unwrap());
    assert!(matches!(
        OtlpHttp::new(&endpoint, Some(private)),
        Err(ExportError::Configuration)
    ));
    assert!(matches!(
        OtlpHttp::new(&format!("{endpoint}?token={private}"), None),
        Err(ExportError::Configuration)
    ));
    let exporter = OtlpHttp::new(&endpoint, None).unwrap();
    let capacity = NonZeroUsize::new(1).unwrap();
    let mut collector = Collector::new("tenant", capacity, vec![]);
    let (send, source) = collector.channel(capacity);
    let mut graph = GraphBuilder::<u64>::new("g", "v");
    graph.diagnostics(send);
    graph
        .node("n", [], |_| async { Ok(NodeOutput::route([])) })
        .unwrap();
    let (run, _) = graph.compile("n").unwrap().start(
        RunIdentity {
            thread: "t".into(),
            run: "r".into(),
            parent: None,
        },
        State::default(),
        RunLimits::default(),
    );
    run.wait().await;
    collector.collect(source).await;
    assert_eq!(collector.missed_events(), 1);
    for (status, body, expected) in [
        (503, json!({"message":private}), ExportError::Unavailable),
        (
            200,
            json!({"partialSuccess":{"rejectedSpans":"1","errorMessage":private}}),
            ExportError::Rejected,
        ),
        (
            200,
            json!({"partialSuccess":{"rejectedSpans":private}}),
            ExportError::Protocol,
        ),
    ] {
        let receive = async {
            let mut request = server.receive().await.unwrap();
            request.start(status, "application/json").await.unwrap();
            request
                .write(&serde_json::to_vec(&body).unwrap())
                .await
                .unwrap();
        };
        let (result, ()) = tokio::join!(exporter.export(&collector.spans()[0]), receive);
        assert_eq!(result, Err(expected));
        assert!(!expected.to_string().contains(private));
    }
}
