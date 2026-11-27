use crate::{Chunk, CitedAnswer, Retriever, answer::answer};
use ironweave::{ModelAdapter, ModelId};
use ironweave_runtime::{
    GraphBuilder, GraphError, NodeOutput, RunError, RunIdentity, RunLimits, RunStatus, State,
};
use serde_json::{Value, json};
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WorkflowError {
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error(transparent)]
    Run(#[from] RunError),
    #[error("invalid retrieval workflow state")]
    State,
}

type Rewrite = Arc<dyn Fn(&str) -> String + Send + Sync>;
type Validate = Arc<dyn Fn(&str, &Chunk) -> bool + Send + Sync>;

#[derive(Clone)]
struct Hybrid {
    rewrite: Rewrite,
    validate: Validate,
}

#[derive(Clone)]
pub struct RagWorkflow {
    retriever: Arc<dyn Retriever>,
    model: Arc<dyn ModelAdapter>,
    model_id: ModelId,
    hybrid: Option<Hybrid>,
}

impl RagWorkflow {
    /// Retrieve the best match once and generate an extractive answer on the shared graph executor.
    pub fn fixed(
        retriever: Arc<dyn Retriever>,
        model: Arc<dyn ModelAdapter>,
        model_id: ModelId,
    ) -> Self {
        Self {
            retriever,
            model,
            model_id,
            hybrid: None,
        }
    }

    /// Rewrite the search query and check the retrieved passage against the original question
    /// before allowing generation. A rejected passage yields `InvalidEvidence`.
    pub fn hybrid(
        mut self,
        rewrite: impl Fn(&str) -> String + Send + Sync + 'static,
        validate: impl Fn(&str, &Chunk) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.hybrid = Some(Hybrid {
            rewrite: Arc::new(rewrite),
            validate: Arc::new(validate),
        });
        self
    }

    pub async fn invoke(
        &self,
        query: &str,
        identity: RunIdentity,
        limits: RunLimits,
    ) -> Result<CitedAnswer, WorkflowError> {
        let mut plan = GraphBuilder::<Value>::new("rag-v1", "passages-v1");
        let (entry, query_field) = if let Some(hybrid) = &self.hybrid {
            let rewrite = Arc::clone(&hybrid.rewrite);
            plan.node("rewrite", ["retrieve"], move |node| {
                let rewrite = Arc::clone(&rewrite);
                async move {
                    let query = rewrite(read_text(&node.state, "question")?);
                    Ok(NodeOutput {
                        writes: State::from([("query".into(), json!(query))]),
                        next: vec!["retrieve".into()],
                    })
                }
            })?;
            ("rewrite", "query")
        } else {
            ("retrieve", "question")
        };
        let retriever = Arc::clone(&self.retriever);
        plan.node("retrieve", ["answer"], move |node| {
            let retriever = Arc::clone(&retriever);
            async move {
                let query = read_text(&node.state, query_field)?;
                let chunks = retriever
                    .retrieve(query, 1)
                    .await
                    .map_err(|e| RunError::Node(e.to_string()))?;
                Ok(NodeOutput {
                    writes: State::from([("passages".into(), json!(chunks))]),
                    next: vec!["answer".into()],
                })
            }
        })?;
        let model = Arc::clone(&self.model);
        let model_id = self.model_id.clone();
        let validate = self
            .hybrid
            .as_ref()
            .map(|settings| Arc::clone(&settings.validate));
        plan.node("answer", [], move |node| {
            let validate = validate.clone();
            let model = Arc::clone(&model);
            let model_id = model_id.clone();
            async move {
                let question = read_text(&node.state, "question")?;
                let chunks: Vec<Chunk> = serde_json::from_value(
                    node.state
                        .get("passages")
                        .cloned()
                        .ok_or_else(|| RunError::Node("missing passages".into()))?,
                )
                .map_err(|e| RunError::Node(e.to_string()))?;
                let result = if validate
                    .is_some_and(|accept| chunks.iter().any(|chunk| !accept(question, chunk)))
                {
                    CitedAnswer::InvalidEvidence
                } else {
                    answer((model.as_ref(), &model_id), question, &chunks)
                        .await
                        .map_err(|e| RunError::Node(e.to_string()))?
                };
                Ok(NodeOutput {
                    writes: State::from([("answer".into(), json!(result))]),
                    next: vec![],
                })
            }
        })?;
        let (run, _) = plan.compile(entry)?.start(
            identity,
            State::from([("question".into(), json!(query))]),
            limits,
        );
        let end = run.wait().await;
        match end.status {
            RunStatus::Succeeded => serde_json::from_value(
                end.state
                    .get("answer")
                    .cloned()
                    .ok_or(WorkflowError::State)?,
            )
            .map_err(|_| WorkflowError::State),
            RunStatus::Failed(error) => Err(error.into()),
            RunStatus::Running => Err(WorkflowError::State),
        }
    }
}

fn read_text<'s>(state: &'s State<Value>, key: &str) -> Result<&'s str, RunError> {
    state
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| RunError::Node(format!("missing {key}")))
}
