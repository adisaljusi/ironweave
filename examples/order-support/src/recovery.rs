//! The approval and recovery path for order A-104.
mod receiver;
use ironweave_runtime::*;
use ironweave_sqlite::SqliteCheckpoints;
pub use receiver::{Ledger, OrderReceiver, validate};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

pub const CALL: &str = "change-1";
const FOLLOW_UP: &str = "follow_up";
const FOLLOW_UP_KEY: &str = "follow_up_operation_key";

fn follow_up_key(owner: &ThreadKey, run: &str) -> String {
    json!([owner.tenant, owner.thread, run, FOLLOW_UP]).to_string()
}
pub fn graph_version() -> GraphVersion {
    GraphVersion::new("orders/1", "order-state/1")
}
pub fn thread() -> ThreadKey {
    ThreadKey::new("reference", "support")
}
pub async fn begin(store: &impl CheckpointStore) -> StoreResult<()> {
    store
        .compare_and_swap(
            &thread(),
            0,
            &Checkpoint::new_input(
                thread(),
                "support-1",
                graph_version(),
                vec!["lookup".into()],
            ),
        )
        .await
}
fn node_error(error: RecoveryError) -> RunError {
    RunError::Node(error.to_string())
}

pub fn workflow<S: CheckpointStore + 'static, R: EffectReceiver + 'static>(
    store: Arc<S>,
    orders: OrderReceiver,
    receiver: Arc<R>,
) -> Result<Graph<Value>, GraphError> {
    observed_workflow(store, orders, receiver, None)
}
pub fn observed_workflow<S: CheckpointStore + 'static, R: EffectReceiver + 'static>(
    store: Arc<S>,
    orders: OrderReceiver,
    receiver: Arc<R>,
    sink: Option<DiagnosticSink>,
) -> Result<Graph<Value>, GraphError> {
    let version = graph_version();
    let mut graph = GraphBuilder::new(version.graph, version.schema);
    if let Some(sink) = sink.clone() {
        graph.diagnostics(sink);
    }
    let reads = orders.clone();
    let lookup_store = store.clone();
    graph.node("lookup", ["review"], move |ctx| {
        let key = ctx.checkpoint;
        let orders = reads.clone();
        let store = lookup_store.clone();
        let diagnostics = sink.clone();
        async move {
            let key = key
                .ok_or_else(|| RunError::Node("order change requires durable execution".into()))?;
            let cp = store.load(&key).await.map_err(node_error)?;
            let read = match cp.completed.get("lookup-1") {
                Some(read) => read.clone(),
                None => {
                    let read = orders.lookup().await.map_err(node_error)?;
                    let mut next = cp.advance().map_err(node_error)?;
                    next.completed.insert("lookup-1".into(), read.clone());
                    store
                        .compare_and_swap(&key, cp.revision, &next)
                        .await
                        .map_err(node_error)?;
                    read
                }
            };
            let policy = crate::agent::policy(
                crate::agent::POLICY_QUERY,
                RunIdentity {
                    run: format!("{}-policy", ctx.identity.run),
                    thread: ctx.identity.thread,
                    parent: Some(ctx.identity.run),
                },
                diagnostics,
            )
            .await
            .map_err(|e| RunError::Node(e.to_string()))?;
            let mut output = NodeOutput::route(["review"]);
            output.writes.insert("policy".into(), json!(policy));
            output.writes.insert("order".into(), read);
            Ok(output)
        }
    })?;
    let review_store = store.clone();
    graph.node("review", ["change"], move |ctx: NodeContext<Value>| {
        let store = review_store.clone();
        let key = ctx.checkpoint;
        async move {
            let key = key
                .ok_or_else(|| RunError::Node("order change requires durable execution".into()))?;
            let cp = store.load(&key).await.map_err(node_error)?;
            let version = ctx
                .state
                .get("order")
                .and_then(|o| o["version"].as_u64())
                .ok_or(RunError::Node("missing lookup".into()))?;
            if cp.interrupt.is_none()
                && !cp.effects.contains_key(CALL)
                && !cp.completed.contains_key(CALL)
            {
                let call = ProposedCall {
                    id: CALL.into(),
                    tool: "change_delivery_note".into(),
                    provider_call_id: None,
                    resource_version: Some(version),
                    arguments: json!({"order":"A-104","note":"leave at front desk"}),
                };
                let next = cp
                    .request_review("review-order", call)
                    .map_err(node_error)?;
                store
                    .compare_and_swap(&key, cp.revision, &next)
                    .await
                    .map_err(node_error)?;
            }
            Ok(NodeOutput::route(["change"]))
        }
    })?;
    graph.node("change", ["follow_up", "change"], move |ctx| {
        let key = ctx.checkpoint;
        let store = store.clone();
        let receiver = receiver.clone();
        async move {
            let key = key
                .ok_or_else(|| RunError::Node("order change requires durable execution".into()))?;
            let cp = store.load(&key).await.map_err(node_error)?;
            if !cp.effects.contains_key(CALL) && cp.completed.contains_key(CALL) {
                return Ok(NodeOutput::route([]));
            }
            let cp = drive_effect(
                store.as_ref(),
                &key,
                &graph_version(),
                CALL,
                receiver.as_ref(),
            )
            .await
            .map_err(node_error)?;
            if matches!(cp.effects.get(CALL), Some(Effect::Receipt { .. })) {
                let mut output = NodeOutput::route([FOLLOW_UP]);
                output.writes.insert(
                    FOLLOW_UP_KEY.into(),
                    Value::String(follow_up_key(&key, &ctx.identity.run)),
                );
                Ok(output)
            } else {
                Ok(NodeOutput::route(["change"]))
            }
        }
    })?;
    graph.node(FOLLOW_UP, [], move |ctx| {
        let orders = orders.clone();
        async move {
            let owner = ctx
                .checkpoint
                .ok_or_else(|| RunError::Node("follow-up requires durable execution".into()))?;
            let key = follow_up_key(&owner, &ctx.identity.run);
            let scheduled = ctx.state.get(FOLLOW_UP_KEY).and_then(Value::as_str) == Some(&key);
            orders
                .follow_up(&key, scheduled)
                .await
                .map_err(node_error)?;
            Ok(NodeOutput::route([]))
        }
    })?;
    graph.compile("lookup")
}
pub async fn demo(directory: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(directory)?;
    let store = Arc::new(SqliteCheckpoints::open(directory.join("checkpoint.db")).await?);
    let orders = OrderReceiver::open(directory.join("receiver.db"), true).await?;
    let graph = workflow(store.clone(), orders.clone(), Arc::new(orders.clone()))?;
    begin(store.as_ref()).await?;
    let (run, _) = graph
        .resume_checkpoint(store.clone(), thread(), RunLimits::default())
        .await?;
    if run.wait().await.status != RunStatus::Succeeded {
        return Err("lookup failed".into());
    }
    let cp = store.load(&thread()).await?;
    let review = cp.interrupt.as_ref().ok_or("expected approval")?;
    let next = cp.decide(
        review,
        Decision::Edit(json!({"order":"A-104","note":"hand to concierge"})),
        validate,
    )?;
    store
        .compare_and_swap(&thread(), cp.revision, &next)
        .await?;
    let (run, _) = graph
        .resume_checkpoint(store.clone(), thread(), RunLimits::default())
        .await?;
    if run.wait().await.status != RunStatus::Succeeded {
        return Err("order change failed".into());
    }
    println!(
        "Order A-104 after edited approval: {:?}",
        orders.audit().await?
    );
    Ok(())
}
