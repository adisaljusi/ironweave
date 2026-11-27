pub mod judge;
use ironweave_eval::{Dataset, Example, TargetConfig};
use ironweave_observe::{Collector, Kind, Span};
use ironweave_retrieval::{Document, MemoryIndex, Retriever};
use ironweave_runtime::{GraphBuilder, NodeOutput, RunError, RunIdentity, RunLimits, State};
use serde_json::{Value, json};
use std::{num::NonZeroUsize, sync::Arc};

pub fn dataset() -> Dataset {
    let examples: Vec<Example> = serde_json::from_str(include_str!(
        "../../../../fixtures/evals/order-support/v1.json"
    ))
    .unwrap();
    Dataset::new("shop", "order-support", examples).unwrap()
}

pub struct Policies {
    index: Arc<MemoryIndex>,
    pub config: TargetConfig,
}

impl Policies {
    pub fn new(delivery: bool) -> Self {
        let mut docs = vec![
            Document::load(
                "returns",
                include_bytes!("../../../../fixtures/orders/policies/returns.txt").as_slice(),
                Default::default(),
            )
            .unwrap(),
        ];
        if delivery {
            docs.push(
                Document::load(
                    "delivery",
                    include_bytes!("../../../../fixtures/orders/policies/delivery.txt").as_slice(),
                    Default::default(),
                )
                .unwrap(),
            );
        }
        Self {
            index: Arc::new(MemoryIndex::new(docs).unwrap()),
            config: TargetConfig::new(
                "policy-search",
                if delivery { "v1" } else { "v2" },
                json!({"delivery":delivery}),
            ),
        }
    }

    pub async fn lookup(&self, input: Value, run_id: &str) -> (Value, Span) {
        let cap = NonZeroUsize::new(16).unwrap();
        let mut collector = Collector::new("shop", cap, vec![]);
        let (sink, receiver) = collector.channel(cap);
        let mut graph = GraphBuilder::<Value>::new("retrieve-v1", "policy-v1");
        graph.diagnostics(sink);
        let index = self.index.clone();
        graph
            .node("retrieve", [], move |ctx| {
                let index = index.clone();
                async move {
                    let query = ctx.state["query"]
                        .as_str()
                        .ok_or_else(|| RunError::Node("query must be text".into()))?;
                    let hits = index
                        .retrieve(query, 1)
                        .await
                        .map_err(|e| RunError::Node(e.to_string()))?;
                    let answer = hits
                        .first()
                        .map(|p| json!({"quote":p.text,"citation":p.citation}));
                    Ok(NodeOutput {
                        writes: State::from([("answer".into(), json!(answer))]),
                        next: vec![],
                    })
                }
            })
            .unwrap();
        let (run, _) = graph.compile("retrieve").unwrap().start(
            RunIdentity {
                run: run_id.into(),
                thread: "orders".into(),
                parent: None,
            },
            State::from([("query".into(), input)]),
            RunLimits::default(),
        );
        let (completed, ()) = tokio::join!(run.wait(), collector.collect(receiver));
        let trace = collector
            .spans()
            .iter()
            .find(|span| span.kind == Kind::Run)
            .unwrap()
            .clone();
        (completed.state["answer"].clone(), trace)
    }
    pub async fn output(&self, input: Value) -> Result<Value, String> {
        Ok(self.lookup(input, "offline").await.0)
    }
}
