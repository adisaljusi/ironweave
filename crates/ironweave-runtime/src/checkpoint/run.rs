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
        self.start_checkpoint(store, key, limits, cp)
    }

    /// Start with the exact revision used to resolve the host's executable bindings.
    pub async fn resume_checkpoint_at<S: CheckpointStore + 'static>(
        &self,
        store: std::sync::Arc<S>,
        key: ThreadKey,
        limits: crate::RunLimits,
        expected: &Checkpoint,
    ) -> StoreResult<(DurableRun<S>, crate::Observer<Value>)> {
        let graph = GraphVersion::new(&self.plan.graph_revision, &self.plan.schema_revision);
        let cp = store.resume(&key, &graph).await?;
        if &cp != expected {
            return Err(RecoveryError::Conflict);
        }
        self.start_checkpoint(store, key, limits, cp)
    }

    fn start_checkpoint<S: CheckpointStore + 'static>(
        &self,
        store: std::sync::Arc<S>,
        key: ThreadKey,
        limits: crate::RunLimits,
        cp: Checkpoint,
    ) -> StoreResult<(DurableRun<S>, crate::Observer<Value>)> {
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
        let graph = cp.graph.clone();
        let commit: crate::executor::CommitHook<Value> = Box::new(move |update| {
            let store = store_handle.clone();
            let key = thread.clone();
            let graph = graph.clone();
            let run_id = run_id.clone();
            Box::pin(async move {
                let commit = async {
                    let mut current = store.resume(&key, &graph).await?;
                    loop {
                        if current.cancelled
                            || current.run != run_id
                            || current.next != update.nodes
                            || current.step != update.step
                            || current.state != *update.previous
                        {
                            return Err(RecoveryError::Conflict);
                        }
                        if let Some(crate::graph::StepReview::Published(review)) = &update.review {
                            if current.revision == review.revision
                                && current.interrupt.as_ref() == Some(review)
                            {
                                return Ok(crate::executor::CommitOutcome::AlreadyParked);
                            }
                            return Err(RecoveryError::Conflict);
                        }
                        let mut next =
                            if let Some(crate::graph::StepReview::Propose(call)) = &update.review {
                                current.request_review(
                                    format!("review/{}/{}", call.id, current.revision),
                                    call.clone(),
                                )?
                            } else {
                                current.advance()?
                            };
                        next.state.clone_from(&update.state);
                        next.next.clone_from(&update.targets);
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
                        match store.compare_and_swap(&key, current.revision, &next).await {
                            Ok(()) => {
                                return Ok(if proceed {
                                    crate::executor::CommitOutcome::Continue
                                } else {
                                    crate::executor::CommitOutcome::Park
                                });
                            }
                            Err(RecoveryError::Conflict) => {
                                let latest = store.resume(&key, &graph).await?;
                                if latest.revision <= current.revision
                                    || latest.bookkeeping == current.bookkeeping
                                {
                                    return Err(RecoveryError::Conflict);
                                }
                                // Only a bookkeeping advance may race a node's commit.
                                current.revision = latest.revision;
                                current.bookkeeping.clone_from(&latest.bookkeeping);
                                if current != latest {
                                    return Err(RecoveryError::Conflict);
                                }
                            }
                            Err(error) => return Err(error),
                        }
                    }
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
