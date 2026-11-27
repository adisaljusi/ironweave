//! The Ironweave SDK for embedding model calls in a Rust application.

pub mod cache;
pub mod composition;

pub use ironweave_core::*;

#[cfg(feature = "agent")]
pub mod agent;

#[cfg(feature = "structured")]
pub mod structured;

#[cfg(feature = "agent")]
pub mod decisions;
#[cfg(feature = "agent")]
pub mod middleware;

#[cfg(feature = "agent")]
pub mod harness;
