//! Débogueur d'exécution : points d'arrêt sur des agents et mode pas à pas.
//!
//! Avant de lancer un agent, l'exécution s'arrête si un point d'arrêt est posé sur lui (réglage
//! `breakpoints:<pipeline>` : `{agents: [id…]}`) ou si l'exécution est en pas à pas. L'utilisateur voit la
//! consigne que l'agent va recevoir, peut la corriger, puis continuer, avancer d'un agent ou arrêter.

use std::collections::BTreeSet;
use std::sync::Mutex;

use forge_db::Db;

use crate::executor::AgentRequest;
use crate::human::HumanGate;

/// Type de la demande affichée à l'utilisateur.
pub const BREAKPOINT_KIND: &str = "breakpoint";

/// Pipelines dont la prochaine exécution démarre en pas à pas.
static ARMED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// Exécutions en pas à pas : pause avant chaque agent.
static STEPPING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn lock(m: &Mutex<BTreeSet<String>>) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// La prochaine exécution de ce pipeline s'arrêtera avant chaque agent.
pub fn arm(pipeline_id: &str) {
    lock(&ARMED).insert(pipeline_id.to_owned());
}

/// Oublie l'état de débogage d'une exécution terminée.
pub fn clear(task_id: &str) {
    lock(&STEPPING).remove(task_id);
}

/// Ce que l'utilisateur a décidé à un point d'arrêt.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Poursuivre jusqu'au prochain point d'arrêt.
    Continue,
    /// Lancer cet agent puis s'arrêter avant le suivant.
    Step,
    Stop,
}

/// Lit la réponse de l'interface : `{"action": "continue" | "step" | "stop", "input": "…"}`.
/// Une réponse illisible vaut « continuer » : un point d'arrêt ne doit jamais bloquer une exécution par erreur.
pub fn parse_answer(answer: &str) -> (Decision, Option<String>) {
    let v: serde_json::Value = serde_json::from_str(answer).unwrap_or_default();
    let decision = match v.get("action").and_then(|a| a.as_str()) {
        Some("step") => Decision::Step,
        Some("stop") => Decision::Stop,
        _ => Decision::Continue,
    };
    let input = v.get("input").and_then(|i| i.as_str()).filter(|s| !s.trim().is_empty()).map(str::to_owned);
    (decision, input)
}

/// S'arrête avant l'agent si un point d'arrêt ou le pas à pas le demande. `Err` : l'utilisateur a arrêté.
pub async fn pause(db: &Db, human: &HumanGate, req: &mut AgentRequest) -> Result<(), String> {
    let Some(pipeline_id) = db.get_task(&req.task_id).await.ok().and_then(|t| t.pipeline_id) else { return Ok(()) };
    if lock(&ARMED).remove(&pipeline_id) {
        lock(&STEPPING).insert(req.task_id.clone());
    }
    let stepping = lock(&STEPPING).contains(&req.task_id);
    let marked = db
        .get_setting(&format!("breakpoints:{pipeline_id}"))
        .await
        .ok()
        .flatten()
        .and_then(|v| v.get("agents").and_then(|a| a.as_array()).map(|a| a.iter().any(|x| x.as_str() == Some(req.agent.id.as_str()))))
        .unwrap_or(false);
    if !stepping && !marked {
        return Ok(());
    }
    let title = if marked { format!("Point d'arrêt avant « {} »", req.agent.name) } else { format!("Pas à pas : avant « {} »", req.agent.name) };
    let answer = human.ask(&req.task_id, &req.agent.id, BREAKPOINT_KIND, &title, &req.input).await?;
    let (decision, input) = parse_answer(&answer);
    if let Some(input) = input {
        req.input = input;
    }
    match decision {
        Decision::Continue => {
            lock(&STEPPING).remove(&req.task_id);
            Ok(())
        }
        Decision::Step => {
            lock(&STEPPING).insert(req.task_id.clone());
            Ok(())
        }
        Decision::Stop => Err("exécution arrêtée au point d'arrêt".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_parsed_and_default_to_continue() {
        assert_eq!(parse_answer(r#"{"action":"step","input":"nouvelle consigne"}"#), (Decision::Step, Some("nouvelle consigne".to_owned())));
        assert_eq!(parse_answer(r#"{"action":"stop"}"#), (Decision::Stop, None));
        assert_eq!(parse_answer(r#"{"action":"continue","input":"  "}"#), (Decision::Continue, None));
        assert_eq!(parse_answer("n'importe quoi"), (Decision::Continue, None));
    }
}
