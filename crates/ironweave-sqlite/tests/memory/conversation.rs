use ironweave_core::{
    ContentBlock, MemoryHandle, Message, Role, ToolContext, ToolError, ToolOutput, ToolRegistry,
};
use ironweave_runtime::{
    Checkpoint, CheckpointStore, GraphBuilder, GraphVersion, NodeOutput, RunError, RunLimits,
    RunStatus, ThreadKey,
};
use ironweave_sqlite::{SqliteCheckpoints, SqliteMemoryStore};
use ironweave_testkit::storage_contract::namespace;
use serde_json::{Value, json};
use std::{error::Error, path::Path, sync::Arc};

pub async fn conversation_turn(
    path: &Path,
    thread: &str,
    prompt: &'static str,
) -> Result<Vec<Message>, Box<dyn Error>> {
    let key = ThreadKey::new("shop", thread);
    let checkpoints = Arc::new(SqliteCheckpoints::open(path).await?);
    let handle = MemoryHandle::new(
        namespace("shop", "alice"),
        Arc::new(SqliteMemoryStore::open(path).await?),
    );
    let host = ToolContext::new("alice", ["delivery"]).with_memory(handle);
    let mut tools = ToolRegistry::default();
    tools.register::<Option<String>, _, _>(
        "delivery",
        "Read or change the delivery preference",
        |place, context| async move {
            let memory = context.memory().expect("host supplied delivery memory");
            if let Some(place) = place {
                memory
                    .put("delivery", &json!(place))
                    .await
                    .map_err(|e| ToolError::Handler(e.to_string()))?;
            }
            let place = memory
                .get("delivery")
                .await
                .map_err(|e| ToolError::Handler(e.to_string()))?;
            Ok(ToolOutput::new(
                place
                    .as_ref()
                    .and_then(Value::as_str)
                    .unwrap_or("unspecified"),
            ))
        },
    )?;
    let tools = Arc::new(tools);
    let mut graph = GraphBuilder::<Value>::new("chat/1", "messages/1");
    graph.node("reply", [], move |node| {
        let host = host.clone();
        let tools = tools.clone();
        async move {
            let place = prompt.strip_prefix("Deliver to the ");
            let call = tools
                .prepare("delivery-1", "delivery", json!(place), host)
                .map_err(|error| RunError::Node(error.to_string()))?;
            let reply = call()
                .await
                .map_err(|error| RunError::Node(error.to_string()))?
                .output;
            let mut messages: Vec<Message> = node
                .state
                .get("messages")
                .map(|m| serde_json::from_value(m.clone()))
                .transpose()
                .map_err(|error| RunError::Node(error.to_string()))?
                .unwrap_or_default();
            messages.push(Message::user(prompt));
            messages.push(Message {
                role: Role::Assistant,
                content: vec![ContentBlock::text(reply)],
            });
            let mut output = NodeOutput::route([]);
            output.writes.insert("messages".into(), json!(messages));
            Ok(output)
        }
    })?;
    let version = GraphVersion::new("chat/1", "messages/1");
    let next = vec!["reply".into()];
    let input = match checkpoints.resume(&key, &version).await {
        Ok(previous) => previous.new_turn(format!("{thread}-{}", previous.revision), next)?,
        Err(ironweave_runtime::RecoveryError::Missing) => {
            Checkpoint::new_input(key.clone(), format!("{thread}-0"), version, next)
        }
        Err(error) => return Err(error.into()),
    };
    checkpoints
        .compare_and_swap(&key, input.revision - 1, &input)
        .await?;
    let (run, _) = graph
        .compile("reply")?
        .resume_checkpoint(checkpoints.clone(), key.clone(), RunLimits::default())
        .await?;
    assert_eq!(run.wait().await.status, RunStatus::Succeeded);
    Ok(serde_json::from_value(
        checkpoints.load(&key).await?.state["messages"].clone(),
    )?)
}
