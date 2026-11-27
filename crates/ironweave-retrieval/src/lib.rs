//! Load passages with source metadata and share one retriever across workflows and tools.
mod document;
mod search;

pub use document::{Chunk, ChunkId, Citation, Document, Metadata, SourceId};
pub use search::{ExternalSearchFixture, MemoryIndex, RetrievalError, RetrievalFuture, Retriever};

mod answer;
mod tool;
mod workflow;
pub use answer::CitedAnswer;
pub use tool::register_retrieval_tool;
pub use workflow::{RagWorkflow, WorkflowError};
