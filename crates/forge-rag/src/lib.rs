//! Base de connaissance (RAG) : découpage (AST / sections), embeddings, recherche
//! vectorielle `sqlite-vec` et chat avec citations.

pub mod chat;
pub mod chunk;
pub mod embed;
pub mod engine;
pub mod error;
pub mod ingest;
pub mod store;

pub use chat::{ChatEvent, Citation};
pub use embed::{Embedder, EmbedderFactory, HashEmbedder};
pub use engine::{IndexReport, RagEngine};
pub use error::{RagError, RagResult};
pub use ingest::KbSource;
pub use store::Hit;
