//! Intervention humaine pendant qu'un agent travaille : il pose une question, ou demande
//! l'autorisation d'exécuter une action sensible, et attend la réponse.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::oneshot;
use ts_rs::TS;

use crate::events::{BusEvent, MessageBus};

/// Demande en attente d'une réponse humaine.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct HumanRequest {
    pub id: String,
    pub task_id: String,
    pub agent_id: String,
    /// « question » (réponse libre) ou « confirmation » (autoriser / refuser une action).
    pub kind: String,
    pub title: String,
    pub detail: String,
    #[ts(type = "string")]
    pub requested_at: DateTime<Utc>,
}

type Slot = (HumanRequest, oneshot::Sender<String>);

/// File des demandes en attente, partagée entre l'exécuteur (qui demande) et l'interface (qui répond).
pub struct HumanGate {
    pending: Mutex<HashMap<String, Slot>>,
    /// Outils autorisés « pour la session » : plus de confirmation jusqu'à l'arrêt de l'application.
    allowed: Mutex<HashSet<String>>,
    bus: Option<MessageBus>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Retire la demande si l'agent qui attend est interrompu (exécution arrêtée).
struct Cleanup<'a> {
    gate: &'a HumanGate,
    id: String,
    task_id: String,
    agent_id: String,
}

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        lock(&self.gate.pending).remove(&self.id);
        self.gate.publish(&self.task_id, &self.agent_id, false);
    }
}

impl HumanGate {
    pub fn new(bus: Option<MessageBus>) -> Arc<Self> {
        Arc::new(Self { pending: Mutex::new(HashMap::new()), allowed: Mutex::new(HashSet::new()), bus })
    }

    fn publish(&self, task_id: &str, agent_id: &str, pending: bool) {
        if let Some(bus) = &self.bus {
            bus.publish(BusEvent::Human { task_id: task_id.to_owned(), agent_id: agent_id.to_owned(), pending });
        }
    }

    /// Enregistre la demande et attend la réponse. `Err` si l'exécution est arrêtée entre-temps.
    pub async fn ask(&self, task_id: &str, agent_id: &str, kind: &str, title: &str, detail: &str) -> Result<String, String> {
        let (tx, rx) = oneshot::channel();
        let request = HumanRequest {
            id: forge_db::new_id(),
            task_id: task_id.to_owned(),
            agent_id: agent_id.to_owned(),
            kind: kind.to_owned(),
            title: title.to_owned(),
            detail: detail.to_owned(),
            requested_at: Utc::now(),
        };
        let _cleanup = Cleanup { gate: self, id: request.id.clone(), task_id: task_id.to_owned(), agent_id: agent_id.to_owned() };
        lock(&self.pending).insert(request.id.clone(), (request, tx));
        self.publish(task_id, agent_id, true);
        rx.await.map_err(|_| "aucune réponse : la demande a été annulée".to_owned())
    }

    /// Dispense désormais l'outil de confirmation pour le reste de la session.
    pub fn allow_for_session(&self, tool: &str) {
        lock(&self.allowed).insert(tool.to_owned());
    }

    pub fn is_allowed(&self, tool: &str) -> bool {
        lock(&self.allowed).contains(tool)
    }

    pub fn pending(&self) -> Vec<HumanRequest> {
        let mut v: Vec<HumanRequest> = lock(&self.pending).values().map(|(r, _)| r.clone()).collect();
        v.sort_by_key(|r| r.requested_at);
        v
    }

    /// Transmet la réponse ; `false` si la demande n'attend plus.
    pub fn answer(&self, id: &str, text: String) -> bool {
        let slot = lock(&self.pending).remove(id);
        slot.is_some_and(|(_, tx)| tx.send(text).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn question_waits_for_the_answer_and_cleans_up_when_dropped() {
        let gate = HumanGate::new(None);
        let g = gate.clone();
        let asking = tokio::spawn(async move { g.ask("t", "a", "question", "Quel ton ?", "").await });
        let id = loop {
            if let Some(r) = gate.pending().first() {
                break r.id.clone();
            }
            tokio::task::yield_now().await;
        };
        assert!(gate.answer(&id, "Enfantin".into()));
        assert_eq!(asking.await.ok(), Some(Ok("Enfantin".to_owned())));
        assert!(gate.pending().is_empty());

        // Agent interrompu pendant l'attente : la demande disparaît.
        let g = gate.clone();
        let asking = tokio::spawn(async move { g.ask("t", "a", "question", "?", "").await });
        while gate.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        asking.abort();
        let _ = asking.await;
        assert!(gate.pending().is_empty());
    }
}
