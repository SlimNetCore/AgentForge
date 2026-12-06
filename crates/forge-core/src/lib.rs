//! Modèles de domaine (Agent, Pipeline, Skill, Task, Message), clients LLM,
//! boucle d'exécution d'un agent et gestion des secrets.
//!
//! Les types exposés au frontend dérivent `ts_rs::TS` : les bindings TypeScript
//! sont générés dans `ui/src/bindings` via `cargo test -p forge-core`.

pub mod error;
pub mod llm;
pub mod models;
pub mod policy;
pub mod runtime;
pub mod secrets;

pub use error::{CoreError, CoreResult};
