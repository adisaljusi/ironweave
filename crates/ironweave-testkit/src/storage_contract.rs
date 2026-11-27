//! Conformance assertions for memory and checkpoint adapters run against empty fixture stores.
use ironweave_core::{MemoryHandle, MemoryNamespace, MemoryStore, SubjectId, TenantId};
use serde_json::json;
use std::sync::Arc;

pub fn namespace(tenant: &str, subject: &str) -> MemoryNamespace {
    MemoryNamespace::new(TenantId::new(tenant), SubjectId::new(subject))
}

/// Verify a missing value, JSON null, replacement, and tenant/subject isolation.
pub async fn namespaced_values(store: Arc<dyn MemoryStore>) {
    let own = MemoryHandle::new(namespace("shop", "alice"), store.clone());
    let subject = MemoryHandle::new(namespace("shop", "bob"), store.clone());
    let tenant = MemoryHandle::new(namespace("other", "alice"), store);
    own.put("delivery", &json!("door")).await.unwrap();
    own.put("delivery", &json!({"place":"desk"})).await.unwrap();
    own.put("empty", &json!(null)).await.unwrap();
    assert_eq!(subject.get("delivery").await.unwrap(), None);
    assert_eq!(tenant.get("delivery").await.unwrap(), None);
    subject.put("delivery", &json!("locker")).await.unwrap();
    tenant.put("delivery", &json!("counter")).await.unwrap();
    assert_eq!(
        subject.get("delivery").await.unwrap(),
        Some(json!("locker"))
    );
    assert_eq!(
        tenant.get("delivery").await.unwrap(),
        Some(json!("counter"))
    );
    assert_eq!(own.get("empty").await.unwrap(), Some(json!(null)));
    assert_eq!(
        own.get("delivery").await.unwrap(),
        Some(json!({"place":"desk"}))
    );
}

/// Verify a stale checkpoint writer cannot replace another turn, change another
/// thread, or erase the preference shared by those threads.
pub async fn stale_checkpoint<C: ironweave_runtime::CheckpointStore>(
    checkpoints: &C,
    store: Arc<dyn MemoryStore>,
) {
    use ironweave_runtime::{Checkpoint, GraphVersion, RecoveryError, ThreadKey};

    let scope = namespace("shop", "customer");
    let memory = MemoryHandle::new(scope, store);
    memory.put("delivery", &json!("reception")).await.unwrap();
    let a = ThreadKey::new("shop", "A");
    let b = ThreadKey::new("shop", "B");
    let graph = GraphVersion::new("chat/1", "messages/1");
    let mut first = Checkpoint::new_input(a.clone(), "a1", graph.clone(), vec![]);
    first.state.insert("messages".into(), json!(["initial A"]));
    checkpoints.compare_and_swap(&a, 0, &first).await.unwrap();

    let mut current = first.new_turn("a2", vec![]).unwrap();
    current
        .state
        .insert("messages".into(), json!(["initial A", "second A"]));
    checkpoints
        .compare_and_swap(&a, first.revision, &current)
        .await
        .unwrap();
    let mut other = Checkpoint::new_input(b.clone(), "b1", graph, vec![]);
    other.state.insert("messages".into(), json!(["only B"]));
    checkpoints.compare_and_swap(&b, 0, &other).await.unwrap();

    let mut stale = first.new_turn("stale", vec![]).unwrap();
    stale.state.clear();
    assert!(matches!(
        checkpoints
            .compare_and_swap(&a, first.revision, &stale)
            .await,
        Err(RecoveryError::Conflict)
    ));
    assert_eq!(checkpoints.load(&a).await.unwrap(), current);
    assert_eq!(
        checkpoints.load_revision(&a, first.revision).await.unwrap(),
        first
    );
    assert_eq!(checkpoints.load(&b).await.unwrap(), other);
    assert_eq!(
        memory.get("delivery").await.unwrap(),
        Some(json!("reception"))
    );
}
