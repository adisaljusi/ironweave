use crate::{Chunk, Document, SourceId};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    future::Future,
    pin::Pin,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RetrievalError {
    #[error("failed to load UTF-8 document")]
    Read(#[from] std::io::Error),
    #[error("source ID is blank")]
    EmptySource,
    #[error("duplicate document source {0:?}")]
    DuplicateSource(SourceId),
    #[error("search backend failed")]
    Backend(#[source] Box<dyn Error + Send + Sync>),
}

pub type RetrievalFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<Chunk>, RetrievalError>> + Send + 'a>>;

/// Return up to `limit` relevant passages, best first. No match yields an empty vector.
/// Dropping the future cancels this caller's interest in the search.
///
/// ```
/// use ironweave_retrieval::{Document, MemoryIndex, Retriever, RetrievalError};
/// async fn example() -> Result<(), RetrievalError> {
///     let doc = Document::load("policy", &b"Refunds take a week"[..], Default::default())?;
///     let index = MemoryIndex::new([doc])?;
///     let hits = index.retrieve("refunds", 1).await?;
///     assert_eq!(hits[0].citation.source_id.as_str(), "policy");
///     Ok(())
/// }
/// ```
pub trait Retriever: Send + Sync {
    fn retrieve<'a>(&'a self, query: &'a str, limit: usize) -> RetrievalFuture<'a>;
}

// Sparse binary term vectors provide a deterministic fixture embedding without a model service.
#[derive(Default)]
struct Embedding(BTreeSet<String>);

impl Embedding {
    fn encode(text: &str) -> Self {
        Self(
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .map(str::to_lowercase)
                .collect(),
        )
    }

    fn similarity(&self, candidate: &Self) -> f64 {
        let common = self.0.intersection(&candidate.0).count();
        if common == 0 {
            return 0.0;
        }
        common as f64 / ((self.0.len() as f64) * (candidate.0.len() as f64)).sqrt()
    }
}

type Reranker = Box<dyn Fn(&str, &Chunk) -> i64 + Send + Sync>;

pub struct MemoryIndex {
    chunks: Vec<(Chunk, Embedding)>,
    reranker: Option<Reranker>,
}

impl MemoryIndex {
    pub fn new(documents: impl IntoIterator<Item = Document>) -> Result<Self, RetrievalError> {
        let mut sources = BTreeSet::new();
        let mut chunks = Vec::new();
        for document in documents {
            if document.source_id.as_str().trim().is_empty() {
                return Err(RetrievalError::EmptySource);
            }
            if !sources.insert(document.source_id.clone()) {
                return Err(RetrievalError::DuplicateSource(document.source_id));
            }
            chunks.extend(document.split().into_iter().map(|chunk| {
                let embedding = Embedding::encode(&chunk.text);
                (chunk, embedding)
            }));
        }
        Ok(Self {
            chunks,
            reranker: None,
        })
    }

    /// Rescore lexical matches before truncation. Higher scores win, then similarity and citation.
    pub fn with_reranker(
        mut self,
        rank: impl Fn(&str, &Chunk) -> i64 + Send + Sync + 'static,
    ) -> Self {
        self.reranker = Some(Box::new(rank));
        self
    }
}

impl Retriever for MemoryIndex {
    fn retrieve<'a>(&'a self, query: &'a str, limit: usize) -> RetrievalFuture<'a> {
        Box::pin(async move {
            let embedding = Embedding::encode(query);
            let mut hits = Vec::new();
            for (chunk, vector) in &self.chunks {
                let similarity = embedding.similarity(vector);
                if similarity > 0.0 {
                    let score = self.reranker.as_ref().map_or(0, |rank| rank(query, chunk));
                    hits.push((score, similarity, chunk));
                }
            }
            hits.sort_by(|(a, x, left), (b, y, right)| {
                b.cmp(a)
                    .then_with(|| y.total_cmp(x))
                    .then_with(|| left.citation.cmp(&right.citation))
            });
            Ok(hits
                .into_iter()
                .take(limit)
                .map(|(_, _, chunk)| chunk.clone())
                .collect())
        })
    }
}

/// Replay ranked results supplied by a search service for an exact query, without indexing.
#[derive(Default)]
pub struct ExternalSearchFixture(pub BTreeMap<String, Vec<Chunk>>);

impl Retriever for ExternalSearchFixture {
    fn retrieve<'a>(&'a self, query: &'a str, limit: usize) -> RetrievalFuture<'a> {
        Box::pin(async move {
            Ok(self
                .0
                .get(query)
                .into_iter()
                .flatten()
                .take(limit)
                .cloned()
                .collect())
        })
    }
}
