use ironweave::{cache::ModelCache, *};
use ironweave_runtime::{
    CheckpointStore, Decision, Effect, EffectReceiver, Intent, ReceiverReply, RecoveryError,
    RunLimits, RunStatus, StoreResult, ThreadKey,
};
use ironweave_sqlite::SqliteCheckpoints;
use ironweave_testkit::ScriptedModel;
use order_support::recovery::{CALL, OrderReceiver, begin, thread, validate, workflow};
use serde_json::{Value, json};
use std::{error::Error, num::NonZeroUsize, path::Path, process::Command, sync::Arc};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const AFTER_WRITE: i32 = 73;

struct ExitAfterWrite(OrderReceiver);
impl EffectReceiver for ExitAfterWrite {
    fn keyed(&self) -> bool {
        self.0.keyed()
    }
    async fn dispatch(&self, intent: &Intent) -> StoreResult<ReceiverReply> {
        match self.0.dispatch(intent).await? {
            ReceiverReply::Accepted(_) => std::process::exit(AFTER_WRITE),
            other => Ok(other),
        }
    }
    async fn receipt(&self, key: &str) -> StoreResult<Option<Value>> {
        self.0.receipt(key).await
    }
}

pub async fn crash_worker(dir: &Path) -> Result<()> {
    let store = Arc::new(SqliteCheckpoints::open(dir.join("checkpoint.db")).await?);
    let orders = OrderReceiver::open(dir.join("receiver.db"), true).await?;
    let graph = workflow(
        store.clone(),
        orders.clone(),
        Arc::new(ExitAfterWrite(orders.clone())),
    )?;
    begin(store.as_ref()).await?;
    let (run, _) = graph
        .resume_checkpoint(store.clone(), thread(), RunLimits::default())
        .await?;
    assert_eq!(run.wait().await.status, RunStatus::Succeeded);
    let pending = store.load(&thread()).await?;
    assert_eq!(orders.audit().await?.mutations, 0);
    let review = pending.interrupt.as_ref().expect("delivery note review");
    let next = pending.decide(review, Decision::Approve, validate)?;
    store
        .compare_and_swap(&thread(), pending.revision, &next)
        .await?;
    let (run, _) = graph
        .resume_checkpoint(store, thread(), RunLimits::default())
        .await?;
    panic!(
        "worker passed the post-commit barrier: {:?}",
        run.wait().await.status
    );
}

pub async fn recover(dir: &Path) -> Result<()> {
    let status = Command::new(std::env::current_exe()?)
        .args(["--exact", "post_write_worker", "--ignored", "--nocapture"])
        .env("QUALIFIED_ORDER_DIRECTORY", dir)
        .status()?;
    assert_eq!(status.code(), Some(AFTER_WRITE));
    let store = Arc::new(SqliteCheckpoints::open(dir.join("checkpoint.db")).await?);
    let orders = OrderReceiver::open(dir.join("receiver.db"), true).await?;
    let crashed = store.load(&thread()).await?;
    let Effect::Dispatched(intent) = &crashed.effects[CALL] else {
        panic!("missing unacknowledged intent")
    };
    let ledger = orders.audit().await?;
    assert_eq!((ledger.mutations, ledger.followups), (1, 0));
    assert_eq!(ledger.keys, [Some(intent.operation_key.clone())]);
    let foreign = ThreadKey::new("foreign", thread().thread);
    assert!(matches!(
        store.load(&foreign).await,
        Err(RecoveryError::Missing)
    ));
    assert!(matches!(
        store.load_revision(&foreign, crashed.revision).await,
        Err(RecoveryError::Missing)
    ));
    let graph = workflow(store.clone(), orders.clone(), Arc::new(orders.clone()))?;
    let (run, _) = graph
        .resume_checkpoint(store.clone(), thread(), RunLimits::default())
        .await?;
    assert_eq!(run.wait().await.status, RunStatus::Succeeded);
    let final_cp = store.load(&thread()).await?;
    assert!(
        matches!(&final_cp.effects[CALL], Effect::Receipt { intent: saved, result } if saved == intent && result == &json!({"version":2}))
    );
    let ledger = orders.audit().await?;
    assert_eq!(
        (ledger.mutations, ledger.followups, ledger.reads),
        (1, 1, 1)
    );
    assert_eq!(ledger.keys, vec![Some(intent.operation_key.clone()); 2]);
    println!(
        "post-write child exit {AFTER_WRITE}, foreign current and historic checkpoints missing, recovery ledger {ledger:?}"
    );
    Ok(())
}

pub async fn changed_schema() -> Result<()> {
    let mut request = ModelRequest {
        model: ModelId::from_config(Some("schema-fixture"))?,
        messages: vec![Message::user("Which order?")],
        options: ModelOptions {
            tools: vec![ToolDefinition {
                name: "lookup".into(),
                description: "Look up an order".into(),
                strict: true,
                parameters: json!({"type":"object","properties":{"order":{"type":"string"}},"required":["order"],"additionalProperties":false}),
            }],
            ..Default::default()
        },
    };
    let provider = Arc::new(ScriptedModel::new(
        ModelCapabilities {
            tool_calling: true,
            ..ModelCapabilities::text_only()
        },
        request.clone(),
        ModelResponse {
            model: request.model.clone(),
            content: vec![ContentBlock::text("A-104")],
            usage: None,
            provider_metadata: Default::default(),
        },
    ));
    let model = ModelCache::new(provider.clone(), NonZeroUsize::MIN)
        .scoped(TenantId::new("reference"), "orders")?;
    let first = invoke(&model, &request).await?;
    assert_eq!(invoke(&model, &request).await?, first);
    assert_eq!(provider.invocations(), 1);
    request.options.tools[0].parameters["properties"]["order"]["minLength"] = json!(1);
    // The fixture accepts only the original schema. A cache hit would mask its refusal.
    assert!(matches!(
        invoke(&model, &request).await,
        Err(ModelError::Adapter(_))
    ));
    assert_eq!(provider.invocations(), 2);
    println!("model calls after original, repeated, changed tool schema: 1, 1, 2");
    Ok(())
}
