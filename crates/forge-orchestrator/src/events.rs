//! Bus d'événements typé (`tokio::sync::broadcast`) : chaque interaction inter-agents
//! est diffusée (puis relayée au frontend par `src-tauri/src/events.rs`).

use forge_core::models::{AgentMessage, AgentStep, TaskStatus};
use serde::Serialize;
use tokio::sync::broadcast;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub enum BusEvent {
    /// Échange entre deux agents (spec, demande de revue, approbation, rejet…).
    Message { message: AgentMessage },
    /// Étape détaillée d'un agent (plan, appel d'outil, observation, réponse).
    Step { step: AgentStep },
    /// Un lien « validation humaine » attend (ou vient de recevoir) une décision.
    Approval { task_id: String, from_agent_id: String, to_agent_id: String, pending: bool },
    /// Fragment de texte en cours d'écriture par un agent (affichage au fil de l'eau, non persisté).
    Delta { task_id: String, agent_id: String, text: String },
    /// Un agent attend (ou vient de recevoir) une réponse humaine : question ou confirmation d'action.
    Human { task_id: String, agent_id: String, pending: bool },
    NodeStarted { task_id: String, agent_id: String },
    NodeFinished { task_id: String, agent_id: String, success: bool },
    TaskFinished { task_id: String, status: TaskStatus },
    /// Espace d'équipe : un membre vient de modifier une donnée (`agent`, `pipeline`, `skill`, `knowledge`,
    /// `setting`, `member`, `other`). Jamais de contenu : les autres relisent l'élément selon leurs droits.
    Changed {
        entity: String,
        id: Option<String>,
        /// Nom du membre.
        by: String,
        /// Page d'où vient la modification, pour qu'elle ignore son propre écho.
        client: Option<String>,
        version: Option<i64>,
    },
    /// Espace d'équipe : une ligne du fil d'activité (qui a fait quoi). Jamais de contenu.
    Activity {
        id: String,
        at: String,
        actor_id: Option<String>,
        actor_name: String,
        kind: String,
        subject_type: String,
        subject_id: Option<String>,
        subject_name: String,
        pipeline_id: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct MessageBus {
    tx: broadcast::Sender<BusEvent>,
}

impl MessageBus {
    pub fn new(capacity: usize) -> Self {
        Self { tx: broadcast::channel(capacity).0 }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<BusEvent> {
        self.tx.subscribe()
    }

    pub fn publish(&self, event: BusEvent) {
        // `Err` = aucun abonné : sans conséquence.
        let _ = self.tx.send(event);
    }
}

impl Default for MessageBus {
    fn default() -> Self {
        Self::new(1024)
    }
}
