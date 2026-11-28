use super::*;
use ironweave_runtime::{AgentBookkeeping, CheckpointStore, MemoryCheckpoints, ThreadKey};
use std::sync::Mutex;

struct RestrictSibling;
impl Middleware for RestrictSibling {
    fn wrap_tool<'a>(
        &'a self,
        ctx: &'a PolicyContext,
        call: &'a ToolCall<'a>,
        next: ToolNext<'a>,
    ) -> PolicyFuture<'a, ToolOutput> {
        if call.name == "read" {
            ctx.retain_tools(|name| name != "write");
        }
        next.run()
    }
}

pub(super) async fn run() {
    let grants = ToolContext::new("owner", ["read", "write"]);
    let deliveries = Arc::new(Mutex::new(Vec::new()));
    let definition = AgentDefinition::new("siblings", "1", "1", {
        let deliveries = deliveries.clone();
        let grants = grants.clone();
        move |_| {
            let mut registry = ToolRegistry::default();
            for (name, review) in [
                ("read", ReviewPolicy::Automatic),
                ("write", ReviewPolicy::Required),
            ] {
                let deliveries = deliveries.clone();
                registry.register_with_policy(
                    name,
                    name,
                    ToolPolicy {
                        review,
                        ..Default::default()
                    },
                    move |_: String, _| {
                        let deliveries = deliveries.clone();
                        async move {
                            deliveries.lock().unwrap().push(name);
                            Ok(ToolOutput::new(name))
                        }
                    },
                )?;
            }
            let mut input = request("A");
            input.options.tools = registry.definitions(&grants);
            let response = ModelResponse {
                model: id("A"),
                content: ["read", "write"]
                    .map(|name| ContentBlock::ToolCall {
                        call_id: name.into(),
                        name: name.into(),
                        arguments: json!("sku"),
                    })
                    .to_vec(),
                usage: None,
                provider_metadata: Default::default(),
            };
            let model = ironweave_testkit::ScriptedModel::new(
                ModelCapabilities {
                    tool_calling: true,
                    ..ModelCapabilities::text_only()
                },
                input,
                response,
            );
            Ok(Agent::new(Arc::new(model), registry).with_middleware(Arc::new(RestrictSibling)))
        }
    });
    let key = ThreadKey::new("tenant", "orders");
    let store = Arc::new(MemoryCheckpoints::default());
    let new_config = || {
        let mut c = config();
        c.context = grants.clone();
        c
    };
    let result = definition
        .start(store.clone(), key.clone(), request("A"), new_config())
        .await
        .unwrap()
        .wait()
        .await
        .unwrap();
    assert!(
        matches!(&result,DurableAgentOutcome::Failed(reason) if reason.contains("write")),
        "{result:?}"
    );
    let end = store.load(&key).await.unwrap();
    let mut saw_receipt = false;
    for revision in 1..=end.revision {
        let cp = store.load_revision(&key, revision).await.unwrap();
        if !cp.completed.is_empty() {
            let Some(AgentBookkeeping::V1(allowance)) = cp.bookkeeping else {
                panic!("missing allowance");
            };
            assert!(
                !allowance.tools.contains("write"),
                "receipt visible with old grant at revision {revision}"
            );
            saw_receipt = true;
            break;
        }
    }
    assert!(saw_receipt);
    let reopened = definition
        .resume(store, key, new_config())
        .await
        .unwrap()
        .wait()
        .await
        .unwrap();
    assert_eq!(result, reopened);
    assert_eq!(*deliveries.lock().unwrap(), ["read"]);
}
