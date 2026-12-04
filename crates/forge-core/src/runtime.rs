//! Boucle d'exécution autonome d'un agent : Plan -> Tool call -> Observe -> Reflect.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::error::CoreResult;
use crate::llm::{ChatMessage, ChatRequest, LlmClient, ToolSpec};

/// Outil invocable par un agent. `Err(msg)` est une erreur *observable* par le modèle
/// (elle ne fait pas échouer la boucle).
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    async fn call(&self, args: Value) -> Result<String, String>;
}

#[derive(Default, Clone)]
pub struct ToolRegistry {
    tools: HashMap<String, Arc<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        self.tools.insert(tool.spec().name, tool);
    }

    /// Restreint le registre aux outils autorisés (ex. `allowed-tools` d'un skill).
    pub fn restricted_to(&self, allowed: &[String]) -> Self {
        let tools = self.tools.iter().filter(|(n, _)| allowed.contains(n)).map(|(n, t)| (n.clone(), t.clone())).collect();
        Self { tools }
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        let mut specs: Vec<_> = self.tools.values().map(|t| t.spec()).collect();
        specs.sort_by(|a, b| a.name.cmp(&b.name));
        specs
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools.get(name)
    }
}

/// Événement émis à chaque étape ; la suite complète forme la trace d'exécution.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    Plan { text: String },
    Reflection { text: String },
    ToolCall { name: String, arguments: Value },
    Observation { name: String, output: String, is_error: bool },
    Final { text: String },
}

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub model: String,
    pub temperature: f64,
    pub system_prompt: String,
    pub max_iterations: usize,
}

#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub final_answer: String,
    pub trace: Vec<AgentEvent>,
    pub iterations: usize,
    /// `false` si `max_iterations` a été atteint sans réponse finale.
    pub completed: bool,
}

const PLAN_PROMPT: &str = "Avant d'agir, rédige un plan court et numéroté pour accomplir la tâche. \
Ne fais aucun appel d'outil à cette étape.";
const REFLECT_PROMPT: &str = "Réfléchis aux observations ci-dessus : l'objectif progresse-t-il ? \
Corrige ton plan si nécessaire, puis appelle un outil ou donne la réponse finale.";

const EMPTY_PROMPT: &str = "Ta réponse précédente était vide. Rédige maintenant ta réponse finale complète, en texte, \nsans autre commentaire.";

pub struct AgentRunner<'a> {
    pub llm: &'a dyn LlmClient,
    pub config: AgentConfig,
    pub tools: ToolRegistry,
    pub events: Option<UnboundedSender<AgentEvent>>,
    /// Si défini, le texte du modèle est transmis au fil de l'eau (affichage en direct).
    pub deltas: Option<UnboundedSender<String>>,
}

impl AgentRunner<'_> {
    fn emit(&self, trace: &mut Vec<AgentEvent>, ev: AgentEvent) {
        if let Some(tx) = &self.events {
            // Récepteur fermé = personne n'écoute ; sans conséquence.
            let _ = tx.send(ev.clone());
        }
        trace.push(ev);
    }

    pub async fn run(&self, task: &str) -> CoreResult<RunOutcome> {
        let mut trace = Vec::new();
        let mut messages = vec![ChatMessage::system(&self.config.system_prompt), ChatMessage::user(task)];

        // 1. Plan (sans outils)
        messages.push(ChatMessage::user(PLAN_PROMPT));
        let plan = self.chat(&messages, Vec::new()).await?.content;
        self.emit(&mut trace, AgentEvent::Plan { text: plan.clone() });
        messages.push(ChatMessage::assistant(&plan, vec![]));
        messages.push(ChatMessage::user("Exécute ce plan."));

        let specs = self.tools.specs();
        let mut empty_retries = 0;
        for iteration in 1..=self.config.max_iterations {
            let resp = self.chat(&messages, specs.clone()).await?;

            // Réponse vide (certains modèles s'arrêtent après le plan) : on relance en demandant explicitement la réponse.
            if resp.tool_calls.is_empty() && resp.content.trim().is_empty() && empty_retries < 2 {
                empty_retries += 1;
                tracing::warn!(iteration, "empty model answer; asking for the final answer explicitly");
                messages.push(ChatMessage::user(EMPTY_PROMPT));
                continue;
            }

            // Aucun appel d'outil : réponse finale.
            if resp.tool_calls.is_empty() {
                self.emit(&mut trace, AgentEvent::Final { text: resp.content.clone() });
                return Ok(RunOutcome { final_answer: resp.content, trace, iterations: iteration, completed: true });
            }

            if iteration > 1 && !resp.content.trim().is_empty() {
                self.emit(&mut trace, AgentEvent::Reflection { text: resp.content.clone() });
            }
            messages.push(ChatMessage::assistant(&resp.content, resp.tool_calls.clone()));

            // 2. Tool calls  3. Observe
            for call in &resp.tool_calls {
                self.emit(&mut trace, AgentEvent::ToolCall { name: call.name.clone(), arguments: call.arguments.clone() });
                let (output, is_error) = match self.tools.get(&call.name) {
                    Some(tool) => match tool.call(call.arguments.clone()).await {
                        Ok(o) => (o, false),
                        Err(e) => (e, true),
                    },
                    None => (format!("outil inconnu : {}", call.name), true),
                };
                self.emit(&mut trace, AgentEvent::Observation { name: call.name.clone(), output: output.clone(), is_error });
                messages.push(ChatMessage::tool_result(&call.id, output));
            }

            // 4. Reflect
            messages.push(ChatMessage::user(REFLECT_PROMPT));
        }

        let text = "Nombre maximal d'itérations atteint sans réponse finale.".to_owned();
        self.emit(&mut trace, AgentEvent::Final { text: text.clone() });
        Ok(RunOutcome { final_answer: text, trace, iterations: self.config.max_iterations, completed: false })
    }

    async fn chat(&self, messages: &[ChatMessage], tools: Vec<ToolSpec>) -> CoreResult<crate::llm::ChatResponse> {
        let req = ChatRequest { model: self.config.model.clone(), temperature: self.config.temperature, messages: messages.to_vec(), tools };
        match &self.deltas {
            Some(tx) => self.llm.chat_stream(req, tx).await,
            None => self.llm.chat(req).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;
    use crate::llm::{ChatResponse, ToolCall};

    /// LLM scripté : renvoie les réponses dans l'ordre.
    struct Scripted(Mutex<Vec<ChatResponse>>);
    #[async_trait]
    impl LlmClient for Scripted {
        async fn chat(&self, _: ChatRequest) -> CoreResult<ChatResponse> {
            let mut q = self.0.lock().map_err(|e| crate::CoreError::Llm(e.to_string()))?;
            if q.is_empty() {
                return Err(crate::CoreError::Llm("script exhausted".into()));
            }
            Ok(q.remove(0))
        }
    }

    struct Echo;
    #[async_trait]
    impl Tool for Echo {
        fn spec(&self) -> ToolSpec {
            ToolSpec { name: "echo".into(), description: "echo".into(), parameters: json!({"type": "object"}) }
        }
        async fn call(&self, args: Value) -> Result<String, String> {
            Ok(args.to_string())
        }
    }

    fn resp(content: &str, calls: Vec<ToolCall>) -> ChatResponse {
        ChatResponse { content: content.into(), tool_calls: calls }
    }

    fn runner<'a>(llm: &'a dyn LlmClient, max: usize) -> AgentRunner<'a> {
        let mut tools = ToolRegistry::new();
        tools.register(Arc::new(Echo));
        AgentRunner {
            llm,
            config: AgentConfig { model: "m".into(), temperature: 0.0, system_prompt: "sys".into(), max_iterations: max },
            tools,
            events: None,
            deltas: None,
        }
    }

    #[tokio::test]
    async fn plan_tool_observe_final() {
        let llm = Scripted(Mutex::new(vec![
            resp("1. echo", vec![]),
            resp("", vec![ToolCall { id: "1".into(), name: "echo".into(), arguments: json!({"a": 1}) }]),
            resp("done", vec![]),
        ]));
        let out = runner(&llm, 5).run("t").await;
        let out = out.unwrap_or_else(|e| panic!("run failed: {e}"));
        assert!(out.completed);
        assert_eq!(out.final_answer, "done");
        assert!(matches!(out.trace[0], AgentEvent::Plan { .. }));
        assert!(matches!(out.trace[2], AgentEvent::Observation { is_error: false, .. }));
    }

    #[tokio::test]
    async fn empty_answer_is_retried_with_a_nudge() {
        let llm = Scripted(Mutex::new(vec![resp("plan", vec![]), resp("", vec![]), resp("texte final", vec![])]));
        let out = runner(&llm, 5).run("t").await.unwrap_or_else(|e| panic!("run failed: {e}"));
        assert!(out.completed);
        assert_eq!(out.final_answer, "texte final");
    }

    #[tokio::test]
    async fn unknown_tool_is_observed_and_iteration_cap_holds() {
        let call = || ToolCall { id: "x".into(), name: "nope".into(), arguments: json!({}) };
        let llm = Scripted(Mutex::new(vec![resp("plan", vec![]), resp("", vec![call()]), resp("", vec![call()])]));
        let out = runner(&llm, 2).run("t").await.unwrap_or_else(|e| panic!("run failed: {e}"));
        assert!(!out.completed);
        assert!(out.trace.iter().any(|e| matches!(e, AgentEvent::Observation { is_error: true, .. })));
    }
}
