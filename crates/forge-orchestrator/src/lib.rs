//! Orchestration multi-agents : graphe `petgraph`, bus d'événements, boucle de revue,
//! exécution séquentielle/parallèle et scheduler autonome.

pub mod agent_tools;
pub mod builder_tools;
pub mod debug;
pub mod human;
pub mod nodes;
pub mod prompt;
pub mod engine;
pub mod error;
pub mod events;
pub mod executor;
pub mod graph;
pub mod guard;
pub mod scheduler;
pub mod structured;

pub use human::{HumanGate, HumanRequest};
pub use engine::{HumanDecision, Orchestrator, PendingApproval, ORCHESTRATOR_ID, ORCHESTRATOR_NAME};
pub use error::{OrchestratorError, OrchestratorResult};
pub use events::{BusEvent, MessageBus};
pub use executor::{AgentExecutor, AgentRequest, LlmAgentExecutor, PersonalLlm, ToolProvider};
pub use builder_tools::{ASSISTANT_ID, ASSISTANT_NAME, ASSISTANT_PROMPT};
pub use graph::PipelineGraph;
pub use nodes::result_text;
pub use scheduler::{Scheduler, Trigger};
