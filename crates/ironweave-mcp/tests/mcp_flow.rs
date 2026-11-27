#[path = "mcp_flow/fixtures.rs"]
mod fixtures;
use fixtures::*;
use ironweave::{ToolRegistry, agent::Agent};
use ironweave_mcp::{Elicitations, FormDecision, McpClient};
use ironweave_runtime::{Checkpoint, CheckpointStore, GraphVersion, MemoryCheckpoints, ThreadKey};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;

async fn checkpoint() -> (Arc<MemoryCheckpoints>, Checkpoint) {
    let store = Arc::new(MemoryCheckpoints::default());
    let cp = Checkpoint::new_input(
        ThreadKey::new("shop", "orders"),
        "run-5",
        GraphVersion::new("agent-v1", "conversation-v1"),
        vec!["tools".into()],
    );
    store.compare_and_swap(&cp.owner, 0, &cp).await.unwrap();
    (store, cp)
}
#[tokio::test]
async fn elicited_result() {
    timeout(Duration::from_secs(20), async {
        for http in [false, true] {
            let peer = Peer::start(http, "normal").await;
            let client = McpClient::discover(peer.endpoint.clone()).await.unwrap();
            let server = client.server();
            assert_eq!(
                (&*server.name, &*server.version, &*server.protocol),
                ("warehouse", "7", "2025-06-18")
            );
            assert_eq!(server.capabilities, json!({"tools":{}}));
            assert_eq!(client.tools()[0].name, "lookup");
            let (store, cp) = checkpoint().await;
            let (host, mut inbox) = Elicitations::new(store.clone(), &cp);
            let mut registry = ToolRegistry::default();
            client.register("lookup", &mut registry, host).unwrap();
            let (provider, requests) = model(vec![
                call(),
                json!({"type":"message","content":[{"type":"output_text","text":"found"}]}),
            ])
            .await;
            let agent = Agent::new(Arc::new(provider), registry);
            let (run, _) = agent.stream(request(), config()).unwrap();
            let mut form = inbox.recv().await.unwrap();
            let review = store.load(&cp.owner).await.unwrap().interrupt.unwrap();
            assert_eq!(review.call.id, "order-call-97");
            assert_eq!(review.call.arguments, json!({"order":42}));
            assert_eq!(form.message(), "Which zone?");
            assert_eq!(form.server().name, "warehouse");
            assert_eq!(form.schema()["required"], json!(["zone"]));
            assert!(!requests.is_finished());
            assert!(
                form.respond(&review, FormDecision::Accept(json!({"zone":"unknown"})))
                    .await
                    .is_err()
            );
            assert_eq!(
                store.load(&cp.owner).await.unwrap().interrupt,
                Some(review.clone())
            );
            form.respond(&review, FormDecision::Accept(json!({"zone":"west"})))
                .await
                .unwrap();
            run.wait().await.unwrap();
            let requests = requests.await.unwrap();
            assert_eq!(requests.len(), 2);
            let result = requests[1]["input"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["type"] == "function_call_output")
                .unwrap();
            assert_eq!(result["call_id"], "order-call-97");
            let output: Value = serde_json::from_str(result["output"].as_str().unwrap()).unwrap();
            assert_eq!(output["content"][0]["text"], "west/order-42");
            assert!(store.load(&cp.owner).await.unwrap().interrupt.is_none());
            let events = peer.events();
            assert_eq!(
                events
                    .iter()
                    .filter(|r| r["method"] == "tools/call")
                    .count(),
                1
            );
            assert!(
                events
                    .iter()
                    .any(|r| r["id"] == "form-81"
                        && r["result"]["content"] == json!({"zone":"west"}))
            );
            println!(
                "{}: wire {} -> model {}",
                if http {
                    "streamable HTTP POST/SSE"
                } else {
                    "stdio"
                },
                json!(events),
                result
            );
            peer.close().await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn untrusted_result() {
    timeout(Duration::from_secs(20), reject_untrusted())
        .await
        .unwrap();
}

async fn reject_untrusted() {
    use ironweave::{ContentBlock, ToolContext, ToolError, ToolOutput};
    use ironweave_mcp::McpError;
    use ironweave_runtime::RecoveryError;
    use std::sync::atomic::{AtomicUsize, Ordering};
    for mode in ["schema", "version", "capabilities", "correlation"] {
        let peer = Peer::start(false, mode).await;
        let error = McpClient::discover(peer.endpoint.clone())
            .await
            .unwrap_err();
        assert!(match mode {
            "schema" => matches!(error, McpError::Schema(_)),
            "correlation" => matches!(error, McpError::Transport(_)),
            _ => matches!(error, McpError::Negotiation(_)),
        });
        assert_eq!(
            peer.events()
                .iter()
                .filter(|r| r["method"] == "tools/call")
                .count(),
            0
        );
        println!("{mode}: {error}, zero calls");
        peer.close().await;
    }
    let peer = Peer::start(false, "normal").await;
    let client = McpClient::discover(peer.endpoint.clone()).await.unwrap();
    let (store, cp) = checkpoint().await;
    let (host, mut inbox) = Elicitations::new(store.clone(), &cp);
    let mut registry = ToolRegistry::default();
    client.register("lookup", &mut registry, host).unwrap();
    assert!(matches!(
        registry.prepare("bad", "lookup", json!({"order":0}), config().context),
        Err(ToolError::Arguments(_))
    ));
    assert!(matches!(
        registry.prepare(
            "bad",
            "lookup",
            json!({"order":1}),
            ToolContext::new("guest", ["none"])
        ),
        Err(ToolError::Denied(_))
    ));
    let local_calls = Arc::new(AtomicUsize::new(0));
    let count = local_calls.clone();
    registry
        .register("local", "Local tool", move |_: String, _| {
            count.fetch_add(1, Ordering::SeqCst);
            async { Ok(ToolOutput::new("unexpected dispatch")) }
        })
        .unwrap();
    let dispatch = registry
        .prepare("real", "lookup", json!({"order":2}), config().context)
        .unwrap();
    let hosted =
        json!({"type":"mcp_call","id":"hosted-02","name":"lookup","output":"already done"});
    let (provider, requests) = model(vec![hosted.clone()]).await;
    let outcome = Agent::new(Arc::new(provider), registry)
        .invoke(request(), config())
        .await
        .unwrap();
    assert_eq!(
        outcome.messages.last().unwrap().content,
        [ContentBlock::HostedTool {
            provider: "openai".into(),
            kind: "mcp_call".into(),
            id: "hosted-02".into(),
            data: hosted
        }]
    );
    assert_eq!(requests.await.unwrap().len(), 1);
    let count = peer
        .events()
        .iter()
        .filter(|r| r["method"] == "tools/call")
        .count();
    assert_eq!(count, 0);
    assert_eq!(local_calls.load(Ordering::SeqCst), 0);
    println!(
        "Invalid input, denied tool and provider-hosted mcp_call: zero local and zero MCP dispatches"
    );
    let waiting = tokio::spawn(dispatch());
    let mut form = inbox.recv().await.unwrap();
    let real = form.review().clone();
    let mut foreign = real.clone();
    foreign.call.id = "unrelated".into();
    assert!(matches!(
        form.respond(&foreign, FormDecision::Accept(json!({"zone":"west"})))
            .await,
        Err(McpError::Checkpoint(RecoveryError::Conflict))
    ));
    assert_eq!(
        store.load(&cp.owner).await.unwrap().interrupt,
        Some(real.clone())
    );
    form.respond(&real, FormDecision::Decline).await.unwrap();
    assert!(waiting.await.unwrap().is_err());
    assert!(matches!(
        form.respond(&real, FormDecision::Cancel).await,
        Err(McpError::Closed)
    ));
    assert!(
        peer.events()
            .iter()
            .any(|e| e["id"] == "form-81" && e["result"] == json!({"action":"decline"}))
    );
    println!("Unknown model call ID rejected, decline consumed once on the original wire request");
    peer.close().await;

    let peer = Peer::start(false, "output").await;
    let client = McpClient::discover(peer.endpoint.clone()).await.unwrap();
    let (host, _inbox) = Elicitations::new(store, &cp);
    let mut registry = ToolRegistry::default();
    client.register("lookup", &mut registry, host).unwrap();
    let result = registry
        .prepare("structured", "lookup", json!({"order":5}), config().context)
        .unwrap()()
    .await;
    assert!(
        matches!(result,Err(ToolError::Handler(message)) if message.contains("structured content"))
    );
    println!("Invalid structuredContent rejected against the discovered outputSchema");
    peer.close().await;
}

#[tokio::test]
async fn dropped_form_releases_graph_interrupt() {
    timeout(Duration::from_secs(5), async {
        let peer = Peer::start(false, "normal").await;
        let client = McpClient::discover(peer.endpoint.clone()).await.unwrap();
        let (store, cp) = checkpoint().await;
        let (host, mut inbox) = Elicitations::new(store.clone(), &cp);
        let mut registry = ToolRegistry::default();
        client.register("lookup", &mut registry, host).unwrap();
        let pending = registry
            .prepare("abandoned", "lookup", json!({"order":9}), config().context)
            .unwrap();
        let task = tokio::spawn(pending());
        drop(inbox.recv().await.unwrap());
        assert!(task.await.unwrap().is_err());
        assert!(store.load(&cp.owner).await.unwrap().interrupt.is_none());
        peer.close().await;
    })
    .await
    .unwrap();
}
