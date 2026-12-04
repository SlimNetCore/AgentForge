//! Outils intégrés optionnels d'un agent : déléguer à un autre agent, poser une question à
//! l'humain, et faire confirmer une action sensible avant de l'exécuter.

use std::sync::Arc;

use async_trait::async_trait;
use forge_core::llm::ToolSpec;
use forge_core::models::Agent;
use forge_core::runtime::Tool;
use serde_json::{json, Value};

use crate::events::BusEvent;
use crate::executor::{AgentRequest, LlmAgentExecutor};
use crate::human::HumanGate;

pub const DELEGATE_TOOL: &str = "delegate_to_agent";
pub const ASK_TOOL: &str = "ask_user";
/// Profondeur maximale de délégation (A délègue à B, qui délègue à C…).
pub const MAX_DELEGATION_DEPTH: u32 = 3;

pub const DELEGATE_PROMPT: &str = "\nTu peux confier une sous-tâche à un autre agent avec l'outil `delegate_to_agent` : donne-lui une \
consigne complète et autonome (il ne voit pas ta conversation), puis intègre son résultat dans ton travail.";

pub const ASK_PROMPT: &str = "\nException à la règle d'autonomie : si une information indispensable te manque et qu'aucune hypothèse \
raisonnable n'est possible, pose UNE question précise à l'humain avec l'outil `ask_user` et attends sa réponse.";

// ---------------------------------------------------------------- délégation

pub struct DelegateTool {
    pub executor: LlmAgentExecutor,
    pub task_id: String,
    /// Agents auxquels celui-ci a le droit de déléguer.
    pub targets: Vec<Agent>,
    /// Profondeur de l'agent qui délègue.
    pub depth: u32,
}

#[async_trait]
impl Tool for DelegateTool {
    fn spec(&self) -> ToolSpec {
        let list = self.targets.iter().map(|a| format!("« {} » ({})", a.name, a.role)).collect::<Vec<_>>().join(", ");
        ToolSpec {
            name: DELEGATE_TOOL.into(),
            description: format!(
                "Confie une sous-tâche à un autre agent et renvoie son résultat complet. Agents disponibles : {list}. \
                 L'agent ne voit pas ta conversation : la consigne doit contenir tout le contexte nécessaire."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "agent": {"type": "string", "description": "nom exact de l'agent"},
                    "task": {"type": "string", "description": "consigne complète et autonome"}
                },
                "required": ["agent", "task"]
            }),
        }
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        let name = args.get("agent").and_then(Value::as_str).unwrap_or_default().trim();
        let task = args.get("task").and_then(Value::as_str).unwrap_or_default().trim();
        if task.is_empty() {
            return Err("le champ `task` est requis".into());
        }
        let Some(target) = self.targets.iter().find(|a| a.name.eq_ignore_ascii_case(name)) else {
            return Err(format!(
                "agent inconnu : « {name} ». Agents disponibles : {}",
                self.targets.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
            ));
        };
        let publish = |event: BusEvent| {
            if let Some(bus) = &self.executor.bus {
                bus.publish(event);
            }
        };
        publish(BusEvent::NodeStarted { task_id: self.task_id.clone(), agent_id: target.id.clone() });
        let result = self
            .executor
            .execute_at(AgentRequest { task_id: self.task_id.clone(), agent: target.clone(), input: task.to_owned() }, self.depth + 1)
            .await;
        publish(BusEvent::NodeFinished { task_id: self.task_id.clone(), agent_id: target.id.clone(), success: result.is_ok() });
        result.map_err(|e| format!("{} n'a pas pu terminer : {e}", target.name))
    }
}

// ---------------------------------------------------------------- question à l'humain

pub struct AskTool {
    pub gate: Arc<HumanGate>,
    pub task_id: String,
    pub agent_id: String,
}

#[async_trait]
impl Tool for AskTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: ASK_TOOL.into(),
            description: "Pose une question à l'humain et attend sa réponse (l'exécution est en pause). À réserver aux informations \
                          indispensables qu'aucune hypothèse raisonnable ne peut remplacer. Une seule question, précise, avec le \
                          contexte utile pour y répondre."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "question": {"type": "string", "description": "la question"},
                    "context": {"type": "string", "description": "pourquoi tu en as besoin, et les options envisagées (facultatif)"}
                },
                "required": ["question"]
            }),
        }
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        let question = args.get("question").and_then(Value::as_str).unwrap_or_default().trim();
        if question.is_empty() {
            return Err("le champ `question` est requis".into());
        }
        let context = args.get("context").and_then(Value::as_str).unwrap_or_default();
        self.gate.ask(&self.task_id, &self.agent_id, "question", question, context).await
    }
}

// ---------------------------------------------------------------- confirmation d'une action sensible

/// Réponse de l'interface à une demande de confirmation.
pub const APPROVE: &str = "approve";

/// Enveloppe un outil : chaque appel attend l'accord d'un humain, qui voit l'outil et ses arguments.
pub struct ConfirmTool {
    pub inner: Arc<dyn Tool>,
    pub gate: Arc<HumanGate>,
    pub task_id: String,
    pub agent_id: String,
}

#[async_trait]
impl Tool for ConfirmTool {
    fn spec(&self) -> ToolSpec {
        let mut spec = self.inner.spec();
        spec.description = format!("{} (Cette action demande l'accord d'un humain avant d'être exécutée.)", spec.description);
        spec
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        let name = self.inner.spec().name;
        let detail = serde_json::to_string_pretty(&args).unwrap_or_else(|_| args.to_string());
        let answer = self.gate.ask(&self.task_id, &self.agent_id, "confirmation", &format!("Autoriser l'action « {name} » ?"), &detail).await?;
        if answer.trim() == APPROVE {
            return self.inner.call(args).await;
        }
        let reason = answer.trim().strip_prefix("deny:").unwrap_or(answer.trim()).trim();
        Err(format!(
            "Action refusée par l'humain{}. Ne retente pas cette action telle quelle : adapte ton approche ou termine en expliquant ce qui n'a pas été fait.",
            if reason.is_empty() { String::new() } else { format!(" : {reason}") }
        ))
    }
}
