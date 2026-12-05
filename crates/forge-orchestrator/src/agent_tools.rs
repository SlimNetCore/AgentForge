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
pub const PARALLEL_TOOL: &str = "delegate_parallel";
pub const INFO_TOOL: &str = "pipeline_agent";
pub const TODO_TOOL: &str = "todo_write";
/// Profondeur maximale de délégation (A délègue à B, qui délègue à C…).
pub const MAX_DELEGATION_DEPTH: u32 = 3;

pub const DELEGATE_PROMPT: &str = "\nTu peux confier une sous-tâche à un autre agent avec l'outil `delegate_to_agent` : donne-lui une \
consigne complète et autonome (il ne voit pas ta conversation), puis intègre son résultat dans ton travail.";

pub const ASK_PROMPT: &str = "\nException à la règle d'autonomie : si une information indispensable te manque et qu'aucune hypothèse \
raisonnable n'est possible, pose UNE question précise à l'humain avec l'outil `ask_user` et attends sa réponse.";

// ---------------------------------------------------------------- délégation

#[derive(Clone)]
pub struct DelegateTool {
    pub executor: LlmAgentExecutor,
    pub task_id: String,
    /// Agents auxquels celui-ci a le droit de déléguer.
    pub targets: Vec<Agent>,
    /// Profondeur de l'agent qui délègue.
    pub depth: u32,
    /// Nombre minimal de tours accordé à l'agent délégué (mode harnais : il doit pouvoir mener sa sous-tâche à terme).
    pub min_turns: i64,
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
        let mut agent = target.clone();
        agent.max_iterations = agent.max_iterations.max(self.min_turns);
        let result = self
            .executor
            .execute_at(AgentRequest { task_id: self.task_id.clone(), agent, input: task.to_owned(), delegates: None }, self.depth + 1)
            .await;
        publish(BusEvent::NodeFinished { task_id: self.task_id.clone(), agent_id: target.id.clone(), success: result.is_ok() });
        result.map_err(|e| format!("{} n'a pas pu terminer : {e}", target.name))
    }
}

// ---------------------------------------------------------------- outils de l'orchestrateur (mode harnais)

fn clip_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        format!("{}\n[… coupé]", text.chars().take(max).collect::<String>())
    }
}

/// Plusieurs délégations indépendantes lancées en même temps (trois à la fois au plus).
pub struct ParallelDelegateTool {
    pub inner: DelegateTool,
}

#[async_trait]
impl Tool for ParallelDelegateTool {
    fn spec(&self) -> ToolSpec {
        let list = self.inner.targets.iter().map(|a| format!("« {} »", a.name)).collect::<Vec<_>>().join(", ");
        ToolSpec {
            name: PARALLEL_TOOL.into(),
            description: format!(
                "Confie PLUSIEURS sous-tâches INDÉPENDANTES à des agents, exécutées en parallèle (3 à la fois), et renvoie tous les résultats. \
                 À utiliser quand les sous-tâches ne dépendent pas les unes des autres et ne modifient pas les mêmes fichiers. Agents : {list}."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "tasks": {
                        "type": "array",
                        "description": "les sous-tâches",
                        "items": {
                            "type": "object",
                            "properties": {
                                "agent": {"type": "string", "description": "nom exact de l'agent"},
                                "task": {"type": "string", "description": "consigne complète et autonome"}
                            },
                            "required": ["agent", "task"]
                        }
                    }
                },
                "required": ["tasks"]
            }),
        }
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        let items = args.get("tasks").and_then(Value::as_array).filter(|a| !a.is_empty()).ok_or("le champ `tasks` doit être une liste non vide")?;
        let mut out = Vec::new();
        for chunk in items.chunks(3) {
            let runs = chunk.iter().map(|item| async move {
                let agent = item.get("agent").and_then(Value::as_str).unwrap_or("?").to_owned();
                let res = self.inner.call(item.clone()).await;
                (agent, res)
            });
            for (agent, res) in futures_util::future::join_all(runs).await {
                out.push(match res {
                    Ok(text) => format!("## {agent}\n{text}"),
                    Err(e) => format!("## {agent} — ERREUR\n{e}"),
                });
            }
        }
        Ok(out.join("\n\n"))
    }
}

/// Fiche des agents du pipeline : rôle, modèle, instructions et skills, à la demande.
pub struct AgentInfoTool {
    pub db: forge_db::Db,
    pub agent_ids: Vec<String>,
}

#[async_trait]
impl Tool for AgentInfoTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: INFO_TOOL.into(),
            description: "Sans argument : liste les agents du pipeline avec leur rôle. Avec `agent` : fiche complète de cet agent (instructions, \
                          modèle, skills avec leur contenu). Les skills disent l'objectif et la méthode : lis-les avant de déléguer."
                .into(),
            parameters: json!({"type": "object", "properties": {"agent": {"type": "string", "description": "nom exact de l'agent (facultatif)"}}}),
        }
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        let wanted = args.get("agent").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
        let mut agents = Vec::new();
        for id in &self.agent_ids {
            if let Ok(a) = self.db.get_agent(id).await {
                agents.push(a);
            }
        }
        if wanted.is_empty() {
            return Ok(agents.iter().map(|a| format!("- « {} » ({}) : {}", a.name, a.model, clip_text(&a.role, 300))).collect::<Vec<_>>().join("\n"));
        }
        let Some(a) = agents.iter().find(|a| a.name.eq_ignore_ascii_case(&wanted)) else {
            return Err(format!("agent inconnu : « {wanted} ». Agents : {}", agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")));
        };
        let skills = self.db.skills_for_agent(&a.id).await.unwrap_or_default();
        let skills = skills
            .iter()
            .take(8)
            .map(|s| format!("### Skill « {} » — {}\n{}", s.name, s.description, clip_text(&s.content, 3500)))
            .collect::<Vec<_>>()
            .join("\n\n");
        Ok(format!(
            "# {}\nRôle : {}\nModèle : {} ({}), {} tours maximum\n\n## Instructions\n{}\n\n## Skills\n{}",
            a.name,
            a.role,
            a.model,
            a.provider.as_str(),
            a.max_iterations,
            clip_text(&a.system_prompt, 4000),
            if skills.is_empty() { "(aucun)".to_owned() } else { skills }
        ))
    }
}

/// Liste de tâches de l'orchestrateur : son plan, tenu à jour au fil du travail (visible dans le journal).
#[derive(Default)]
pub struct TodoTool {
    items: std::sync::Mutex<Vec<(String, String)>>,
}

#[async_trait]
impl Tool for TodoTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: TODO_TOOL.into(),
            description: "Écrit (remplace) ta liste de tâches : le plan du travail et son avancement. Appelle-la au début, puis à chaque changement \
                          d'état. Statuts : pending, in_progress (une seule à la fois), completed."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "todos": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "content": {"type": "string"},
                                "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]}
                            },
                            "required": ["content", "status"]
                        }
                    }
                },
                "required": ["todos"]
            }),
        }
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        let todos = args.get("todos").and_then(Value::as_array).ok_or("le champ `todos` doit être une liste")?;
        let parsed: Vec<(String, String)> = todos
            .iter()
            .filter_map(|t| Some((t.get("content")?.as_str()?.to_owned(), t.get("status").and_then(Value::as_str).unwrap_or("pending").to_owned())))
            .collect();
        let doing = parsed.iter().filter(|(_, s)| s == "in_progress").count();
        if doing > 1 {
            return Err(format!("{doing} tâches sont « in_progress » : une seule à la fois."));
        }
        let text = parsed
            .iter()
            .map(|(c, s)| format!("[{}] {c}", match s.as_str() { "completed" => "x", "in_progress" => "~", _ => " " }))
            .collect::<Vec<_>>()
            .join("\n");
        let left = parsed.iter().filter(|(_, s)| s != "completed").count();
        *self.items.lock().map_err(|e| e.to_string())? = parsed;
        Ok(format!("{text}\n\n{left} tâche(s) restante(s)."))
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
/// Autorise l'action et toutes les suivantes du même outil, jusqu'à l'arrêt de l'application.
pub const APPROVE_SESSION: &str = "approve_session";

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
        if self.gate.is_allowed(&name) {
            return self.inner.call(args).await;
        }
        let detail = serde_json::to_string_pretty(&args).unwrap_or_else(|_| args.to_string());
        let answer = self.gate.ask(&self.task_id, &self.agent_id, "confirmation", &format!("Autoriser l'action « {name} » ?"), &detail).await?;
        if answer.trim() == APPROVE_SESSION {
            self.gate.allow_for_session(&name);
            return self.inner.call(args).await;
        }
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
