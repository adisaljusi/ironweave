use ironweave_runtime::*;
use serde_json::{Value, json};
use std::sync::Arc;

struct Receiver {
    changed: bool,
    after: AgentAllowance,
}
impl EffectReceiver for Receiver {
    fn keyed(&self) -> bool {
        true
    }
    fn effective_grants(&self) -> Option<AgentAllowance> {
        Some(self.after.clone())
    }
    async fn dispatch(&self, _: &Intent) -> StoreResult<ReceiverReply> {
        if self.changed {
            Ok(ReceiverReply::VersionChanged(2))
        } else {
            Ok(ReceiverReply::Accepted(json!("saved")))
        }
    }
    async fn receipt(&self, _: &str) -> StoreResult<Option<Value>> {
        Ok(None)
    }
}
fn ready() -> (Checkpoint, AgentAllowance) {
    let grants = AgentAllowance {
        tools: ["first".to_owned(), "second".to_owned()].into(),
        tool_budget: 2,
        model_budget: 1,
        model_calls: 0,
        tool_calls: 0,
    };
    let mut cp = Checkpoint::new_input(
        ThreadKey::new("t", "thread"),
        "run",
        GraphVersion::new("g", "s"),
        vec!["tool".into()],
    );
    cp.bookkeeping = Some(AgentBookkeeping::V1(grants.clone()));
    cp.effects.insert(
        "c".into(),
        Effect::Ready(ProposedCall {
            id: "c".into(),
            tool: "first".into(),
            provider_call_id: Some("p".into()),
            arguments: json!({}),
            resource_version: Some(1),
        }),
    );
    (cp, grants)
}

#[tokio::test]
async fn receipt_commits_middleware_restrictions() -> StoreResult<()> {
    let (cp, grants) = ready();
    let store = MemoryCheckpoints::default();
    store.compare_and_swap(&cp.owner, 0, &cp).await?;
    let mut after = grants.clone();
    after.tools.remove("second");
    let receipt = drive_effect_for_run(
        &store,
        &cp.owner,
        &cp.graph,
        &cp.run,
        "c",
        &grants,
        &Receiver {
            changed: false,
            after,
        },
    )
    .await?;
    let saved = store.load_revision(&cp.owner, receipt.revision).await?;
    assert!(matches!(saved.effects["c"], Effect::Receipt { .. }));
    let Some(AgentBookkeeping::V1(allowance)) = saved.bookkeeping else {
        panic!("missing allowance")
    };
    assert!(!allowance.tools.contains("second"));
    assert_eq!(allowance.tool_calls, 1);
    Ok(())
}

#[tokio::test]
async fn refreshed_review_keeps_its_first_public_revision() -> StoreResult<()> {
    use tokio::sync::Notify;
    for racing_decision in [false, true] {
        let (cp, grants) = ready();
        let store = Arc::new(MemoryCheckpoints::default());
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let gates = (entered.clone(), release.clone());
        store.compare_and_swap(&cp.owner, 0, &cp).await?;
        let mut graph = GraphBuilder::<Value>::new("g", "s");
        let host = store.clone();
        graph
            .node("tool", ["tool"], move |node| {
                let host = host.clone();
                let (entered, release) = gates.clone();
                let grants = grants.clone();
                async move {
                    let key = node.checkpoint.as_ref().unwrap();
                    let cp = drive_effect_for_run(
                        host.as_ref(),
                        key,
                        &GraphVersion::new("g", "s"),
                        &node.identity.run,
                        "c",
                        &grants,
                        &Receiver {
                            changed: true,
                            after: grants.clone(),
                        },
                    )
                    .await
                    .map_err(|e| RunError::Node(e.to_string()))?;
                    assert_eq!(
                        cp.interrupt.as_ref().unwrap().call.resource_version,
                        Some(2)
                    );
                    entered.notify_one();
                    release.notified().await;
                    node.park_at_review(cp.interrupt.unwrap())?;
                    Ok(NodeOutput::route(["tool"]))
                }
            })
            .unwrap();
        let (run, _) = graph
            .compile("tool")
            .unwrap()
            .resume_checkpoint_at(store.clone(), cp.owner.clone(), RunLimits::default(), &cp)
            .await?;
        entered.notified().await;
        let first = store.load(&cp.owner).await?;
        let decision = first.decide(first.interrupt.as_ref().unwrap(), Decision::Approve, |v| {
            Ok(v.clone())
        })?;
        if racing_decision {
            store
                .compare_and_swap(&cp.owner, first.revision, &decision)
                .await?;
        }
        release.notify_one();
        let terminal = run.wait().await;
        if racing_decision {
            assert!(matches!(terminal.status, RunStatus::Failed(_)));
            assert_eq!(store.load(&cp.owner).await?, decision);
        } else {
            assert_eq!(terminal.status, RunStatus::Succeeded);
            assert_eq!(store.load(&cp.owner).await?, first);
            store
                .compare_and_swap(&cp.owner, first.revision, &decision)
                .await?;
        }
    }
    Ok(())
}
