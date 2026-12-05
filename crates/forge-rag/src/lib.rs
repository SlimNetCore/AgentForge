//! Base de connaissance (RAG) : découpage (AST / sections), embeddings, recherche
//! vectorielle `sqlite-vec` et chat avec citations.

pub mod chat;
pub mod chunk;
pub mod embed;
pub mod engine;
pub mod error;
pub mod export;
pub mod ingest;
pub mod media;
pub mod ocr;
pub mod office;
pub mod store;

pub use chat::{knowledge_search_tool, ChatEvent, ChatScope, Citation};
pub use embed::{Embedder, EmbedderFactory, HashEmbedder};
pub use engine::{IndexProgress, IndexReport, RagEngine};
pub use error::{RagError, RagResult};
pub use ingest::KbSource;
pub use store::Hit;
