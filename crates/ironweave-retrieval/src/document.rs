use crate::RetrievalError;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Read};

pub type Metadata = BTreeMap<String, String>;

macro_rules! identifier {
    ($name:ident) => {
        #[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}
identifier!(SourceId);
identifier!(ChunkId);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct Citation {
    pub source_id: SourceId,
    pub chunk_id: ChunkId,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Chunk {
    pub citation: Citation,
    pub metadata: Metadata,
    pub text: String,
}

impl Chunk {
    pub(crate) fn has_provenance(&self) -> bool {
        !self.citation.source_id.as_str().trim().is_empty()
            && !self.citation.chunk_id.as_str().trim().is_empty()
            && !self.text.trim().is_empty()
    }
}

pub struct Document {
    pub source_id: SourceId,
    pub metadata: Metadata,
    pub text: String,
}

impl Document {
    /// Load UTF-8 text from a file or reader. The caller owns the stable source ID and metadata.
    pub fn load(
        source_id: &str,
        mut reader: impl Read,
        metadata: Metadata,
    ) -> Result<Self, RetrievalError> {
        if source_id.trim().is_empty() {
            return Err(RetrievalError::EmptySource);
        }
        let mut text = String::new();
        reader.read_to_string(&mut text)?;
        Ok(Self {
            source_id: SourceId::new(source_id),
            metadata,
            text,
        })
    }

    /// Split nonblank lines into passages. Chunk IDs give half-open UTF-8 byte ranges in the source.
    /// Version mutable sources with the source ID or metadata when retaining historic citations.
    pub fn split(&self) -> Vec<Chunk> {
        let mut offset = 0;
        let mut chunks = Vec::new();
        for line in self.text.split_inclusive('\n') {
            let text = line.trim();
            if !text.is_empty() {
                let start = offset + (line.len() - line.trim_start().len());
                let end = start + text.len();
                chunks.push(Chunk {
                    citation: Citation {
                        source_id: self.source_id.clone(),
                        chunk_id: ChunkId::new(format!("bytes-{start}-{end}")),
                    },
                    text: text.into(),
                    metadata: self.metadata.clone(),
                });
            }
            offset += line.len();
        }
        chunks
    }
}
