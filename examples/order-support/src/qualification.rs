//! Run the embedded fixture to completion, then replay its policy question in an experiment.
use crate::{
    agent::{POLICY_MODEL, POLICY_QUERY, policy},
    recovery::*,
};
use ironweave_eval::{
    Archive, Assessment, Dataset, ExactMatch, Example, TargetConfig, TraceSource,
};
use ironweave_observe::{Collector, Kind, Outcome};
use ironweave_runtime::*;
use ironweave_sqlite::SqliteCheckpoints;
use serde_json::json;
use std::{error::Error, num::NonZeroUsize, path::Path, sync::Arc};

pub async fn run(directory: &Path) -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(directory)?;
    let store = Arc::new(SqliteCheckpoints::open(directory.join("checkpoint.db")).await?);
    begin(store.as_ref()).await?;
    let orders = OrderReceiver::open(directory.join("receiver.db"), true).await?;
    let capacity = NonZeroUsize::new(64).expect("positive channel capacity");
    let mut traces = Collector::new(thread().tenant, capacity, vec![]);
    let (sink, events) = traces.channel(capacity);
    let graph = observed_workflow(
        store.clone(),
        orders.clone(),
        Arc::new(orders.clone()),
        Some(sink),
    )?;
    resume(&graph, &store).await?;
    let checkpoint = store.load(&thread()).await?;
    let review = checkpoint.interrupt.as_ref().ok_or("expected approval")?;
    let passage = &checkpoint.state["policy"];
    println!(
        "Order {}: {}\nPolicy {} / {}: {}\nFixture approving {} at revision {}: {}",
        checkpoint.state["order"]["id"],
        checkpoint.state["order"]["status"],
        passage["citation"]["source_id"],
        passage["citation"]["chunk_id"],
        passage["text"],
        review.call.tool,
        review.revision,
        review.call.arguments
    );
    let approved = checkpoint.decide(review, Decision::Approve, validate)?;
    store
        .compare_and_swap(&thread(), checkpoint.revision, &approved)
        .await?;
    resume(&graph, &store).await?;
    drop(graph);
    traces.collect(events).await;
    std::fs::write(
        directory.join("trace.json"),
        serde_json::to_vec_pretty(traces.spans())?,
    )?;
    let span = traces
        .spans()
        .iter()
        .find(|s| s.kind == Kind::Tool && s.name == "retrieve" && s.outcome == Outcome::Succeeded)
        .ok_or("missing retrieval span")?;
    let dataset = Dataset::new(
        &thread().tenant,
        "order-policy",
        vec![Example {
            id: "delivery".into(),
            input: json!(POLICY_QUERY),
            // Reviewed against edition 1 of fixtures/orders/policies/delivery.txt.
            reference: Some(json!({"source_id":"delivery", "chunk_id":"bytes-40-95"})),
            source: Some(TraceSource {
                trace_id: span.trace_id.clone(),
                span_id: span.span_id.clone(),
            }),
        }],
    )?;
    let config = TargetConfig::new("order-policy-agent", "1", json!({"model":POLICY_MODEL}));
    let experiment = dataset
        .run(
            "qualified-order",
            &config,
            |input| async move {
                let query = input.as_str().ok_or("expected a policy question")?;
                let answer = policy(
                    query,
                    RunIdentity {
                        thread: "evaluation".into(),
                        run: "delivery".into(),
                        parent: None,
                    },
                    None,
                )
                .await
                .map_err(|e| e.to_string())?;
                Ok(json!(answer.citation))
            },
            &ExactMatch,
        )
        .await?;
    Archive::new(directory.join("eval")).save(&experiment)?;
    println!(
        "Receiver {:?}\nTrace {} span {}\nExperiment {} dataset revision {}: {:?}",
        orders.audit().await?,
        span.trace_id,
        span.span_id,
        experiment.id,
        experiment.dataset.revision(),
        experiment.results["delivery"].assessment
    );
    let result = &experiment.results["delivery"];
    if result.assessment != Assessment::scored(100)? || result.output != passage["citation"] {
        return Err("order policy citation failed qualification".into());
    }
    Ok(())
}

async fn resume(
    graph: &Graph<serde_json::Value>,
    store: &Arc<SqliteCheckpoints>,
) -> Result<(), Box<dyn Error>> {
    let (run, _) = graph
        .resume_checkpoint(store.clone(), thread(), RunLimits::default())
        .await?;
    match run.wait().await.status {
        RunStatus::Succeeded => Ok(()),
        RunStatus::Failed(error) => Err(error.into()),
        RunStatus::Running => Err("run returned while still running".into()),
    }
}
