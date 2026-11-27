use super::*;
/// The same graph supervisor used for ephemeral execution, with durable step commits.
pub struct DurableRun<S> {
    run: crate::Run<Value>,
    identity: String,
    graph: GraphVersion,
    store: std::sync::Arc<S>,
    key: ThreadKey,
}
impl<S: CheckpointStore> DurableRun<S> {
    pub async fn cancel(&self) -> StoreResult<()> {
        self.run.cancel();
        crate::cancel_checkpoint(self.store.as_ref(), &self.key, &self.identity, &self.graph)
            .await?;
        Ok(())
    }
    /// Stop and join local graph children when the host loses ownership of this run.
    /// The control plane owns the durable transition associated with that loss.
    pub async fn wait_until(
        self,
        stop: impl std::future::Future<Output = ()>,
    ) -> crate::Snapshot<Value> {
        self.run.wait_until(stop).await
    }
    pub async fn wait(self) -> crate::Snapshot<Value> {
        self.run.wait().await
    }
}
impl crate::Graph<Value> {
    /// Continue a stored work list with this exact graph and state schema. A pending
    /// decision or uncertain effect must be resolved before more work may begin.
    pub async fn resume_checkpoint<S: CheckpointStore + 'static>(
        &self,
        store: std::sync::Arc<S>,
        key: ThreadKey,
        limits: crate::RunLimits,
    ) -> StoreResult<(DurableRun<S>, crate::Observer<Value>)> {
        let graph = GraphVersion::new(&self.plan.graph_revision, &self.plan.schema_revision);
        let cp = store.resume(&key, &graph).await?;
        if cp.cancelled
            || cp.interrupt.is_some()
            || cp
                .effects
                .values()
                .any(|e| matches!(e, Effect::Reconcile(_)))
        {
            return Err(RecoveryError::Conflict);
        }
        if cp
            .next
            .iter()
            .any(|node| !self.plan.nodes.contains_key(node))
        {
            return Err(RecoveryError::Incompatible);
        }
        let store_handle = store.clone();
        let thread = key.clone();
        let run_id = cp.run.clone();
        let commit: crate::executor::CommitHook<Value> = Box::new(move |update| {
            let store = store_handle.clone();
            let key = thread.clone();
            let graph = graph.clone();
            let run_id = run_id.clone();
            Box::pin(async move {
                let commit = async {
                    let current = store.resume(&key, &graph).await?;
                    if current.cancelled
                        || current.run != run_id
                        || current.next != update.nodes
                        || current.step != update.step
                        || current.state != *update.previous
                    {
                        return Err(RecoveryError::Conflict);
                    }
                    let mut next = current.advance()?;
                    next.state = update.state;
                    next.next = update.targets;
                    next.step = update.step.checked_add(1).ok_or(RecoveryError::Conflict)?;
                    let proceed = next.interrupt.is_none()
                        && !next
                            .effects
                            .values()
                            .any(|e| matches!(e, Effect::Reconcile(_)));
                    // The reviewer must see the revision carrying the committed graph state.
                    if let Some(review) = next.interrupt.as_mut() {
                        review.revision = next.revision;
                    }
                    store
                        .compare_and_swap(&key, current.revision, &next)
                        .await?;
                    Ok(proceed)
                }
                .await;
                commit.map_err(|e: RecoveryError| crate::RunError::Node(e.to_string()))
            })
        });
        let run_id = cp.run.clone();
        let identity = crate::RunIdentity {
            thread: key.thread.clone(),
            run: cp.run,
            parent: cp.parent,
        };
        let (run, observer) = self.start_at(
            identity,
            cp.state,
            limits,
            (cp.step, cp.next),
            Some((key.clone(), commit)),
        );
        Ok((
            DurableRun {
                run,
                store,
                key,
                identity: run_id,
                graph: cp.graph,
            },
            observer,
        ))
    }
}
