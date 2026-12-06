//! Boucle d'exécution autonome d'un agent : Plan -> Tool call -> Observe -> Reflect.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::error::{CoreError, CoreResult};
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

    /// Retire des outils du registre (outils interdits par un garde-fou).
    pub fn without(mut self, blocked: &[String]) -> Self {
        self.tools.retain(|n, _| !blocked.contains(n));
        self
    }

    /// Remplace chaque outil nommé par sa version enveloppée (confirmation, audit…).
    pub fn wrap(&mut self, names: &[String], f: impl Fn(Arc<dyn Tool>) -> Arc<dyn Tool>) {
        for name in names {
            if let Some(inner) = self.tools.get(name).cloned() {
                self.tools.insert(name.clone(), f(inner));
            }
        }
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
    /// L'historique a été résumé pour économiser des jetons.
    Compaction { text: String },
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
    /// Modèle léger pour le plan et les résumés d'historique ; `None` = `model`.
    pub light_model: Option<String>,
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
// Formulation volontairement factuelle : demander au modèle d'exposer sa réflexion déclenche, chez certains
// fournisseurs, un refus de sécurité (catégorie « reasoning_extraction »).
const REFLECT_PROMPT: &str = "Tiens compte des résultats ci-dessus. Si l'objectif n'est pas encore atteint, appelle l'outil \
suivant ; sinon donne la réponse finale.";

/// Consigne neutre utilisée après un refus du fournisseur : on ne redemande pas au modèle de « réfléchir »
/// (une demande d'exposer son raisonnement peut elle-même déclencher un filtre).
const RESUME_PROMPT: &str = "Poursuis la tâche : appelle l'outil suivant ou donne la réponse finale.";

const EMPTY_PROMPT: &str = "Ta réponse précédente était vide. Rédige maintenant ta réponse finale complète, en texte, \nsans autre commentaire.";

/// Taille (en caractères) au-delà de laquelle les anciens résultats d'outils sont raccourcis.
const COMPACT_ABOVE_CHARS: usize = 300_000;
/// Nombre de messages récents toujours conservés intacts.
const KEEP_RECENT: usize = 16;
const OLD_MARK: &str = "
[… ancien contenu tronqué pour économiser le contexte ; relis le fichier ou relance l'outil si besoin]";

fn shorten(text: &str, max: usize) -> Option<String> {
    (text.chars().count() > max).then(|| format!("{}{OLD_MARK}", text.chars().take(max).collect::<String>()))
}

fn shorten_args(v: &mut Value) {
    match v {
        Value::String(s) => {
            if let Some(short) = shorten(s, 400) {
                *s = short;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(shorten_args),
        Value::Object(o) => o.values_mut().for_each(shorten_args),
        _ => {}
    }
}

/// Longue exécution (mode harnais : des centaines de tours) : quand l'historique devient énorme, les résultats d'outils
/// et les arguments d'appels les plus anciens sont raccourcis. Aucun message n'est retiré, donc chaque appel garde son
/// résultat ; seuls les gros contenus anciens sont coupés, les derniers messages restent entiers.
/// Au-delà, un résultat d'outil est coupé avant d'entrer dans la conversation (environ 3 000 jetons).
/// Coupé une fois pour toutes à l'entrée, donc le début de la conversation ne change plus : le cache de contexte
/// du fournisseur reste valable. La trace affichée à l'utilisateur garde, elle, le résultat complet.
const MAX_RESULT_CHARS: usize = 12_000;
const RESULT_HEAD_CHARS: usize = 7_000;
const RESULT_TAIL_CHARS: usize = 3_000;
/// En dessous, un résultat identique répété n'est pas remplacé (la note coûterait presque autant).
const MIN_DEDUP_CHARS: usize = 600;

/// Garde le début et la fin d'un long résultat, et dit au modèle comment obtenir le reste.
pub(crate) fn limit_result(output: &str) -> String {
    let total = output.chars().count();
    if total <= MAX_RESULT_CHARS {
        return output.to_owned();
    }
    let head: String = output.chars().take(RESULT_HEAD_CHARS).collect();
    let tail: String = output.chars().skip(total - RESULT_TAIL_CHARS).collect();
    format!(
        "{head}\n\n[… {} caractères omis au milieu pour économiser le contexte. Pour voir une partie précise : `fs_read` accepte `start_line` et `end_line` ; \
         pour une commande ou une recherche, filtre ou limite la sortie (grep, head, plage de lignes).]\n\n{tail}",
        total - RESULT_HEAD_CHARS - RESULT_TAIL_CHARS
    )
}

pub(crate) fn compact_history(messages: &mut [ChatMessage]) {
    let size = |m: &ChatMessage| m.content.chars().count() + m.tool_calls.iter().map(|c| c.arguments.to_string().chars().count()).sum::<usize>();
    if messages.iter().map(size).sum::<usize>() <= COMPACT_ABOVE_CHARS {
        return;
    }
    let old = messages.len().saturating_sub(KEEP_RECENT);
    // Le premier message système et la consigne initiale restent entiers.
    for m in messages.iter_mut().take(old).skip(2) {
        if let Some(short) = shorten(&m.content, 600) {
            m.content = short;
        }
        for c in &mut m.tool_calls {
            shorten_args(&mut c.arguments);
        }
    }
}

/// Taille de l'historique (en caractères, environ 37 000 jetons) à partir de laquelle les anciens tours sont résumés.
const SUMMARIZE_ABOVE_CHARS: usize = 150_000;
/// Nombre de messages récents gardés tels quels après un résumé.
const SUMMARY_KEEP_RECENT: usize = 10;
/// Taille maximale du texte soumis au modèle qui rédige le résumé.
const SUMMARY_INPUT_CHARS: usize = 60_000;

const SUMMARY_SYSTEM: &str = "Tu condenses l'historique d'un agent autonome pour qu'il puisse continuer son travail sans relire les échanges. \
Rédige un résumé factuel, en français, de 600 mots au plus, avec ces rubriques : Objectif ; Déjà fait (fichiers créés ou modifiés, \
commandes lancées et leur résultat) ; Décisions prises ; Erreurs rencontrées et comment elles ont été résolues ; Reste à faire. \
Conserve tel quel les chemins, noms, identifiants, URL et valeurs dont la suite dépend. N'invente rien.";

fn message_size(m: &ChatMessage) -> usize {
    m.content.chars().count() + m.tool_calls.iter().map(|c| c.arguments.to_string().chars().count()).sum::<usize>()
}

/// Indice à partir duquel les messages sont gardés tels quels : jamais au milieu d'un appel d'outil et de ses
/// résultats. `None` si l'historique est trop court pour valoir un résumé.
fn summary_cut(messages: &[ChatMessage]) -> Option<usize> {
    let mut cut = messages.len().checked_sub(SUMMARY_KEEP_RECENT)?;
    while cut > 2 && messages[cut].role == crate::llm::Role::Tool {
        cut -= 1;
    }
    (cut > 4).then_some(cut)
}

/// Texte des messages à résumer, borné : chaque contenu est raccourci, l'ensemble aussi.
fn transcript(old: &[ChatMessage]) -> String {
    let clip = |s: &str, n: usize| -> String { if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s.to_owned() } };
    let per = (SUMMARY_INPUT_CHARS / old.len().max(1)).clamp(200, 2_000);
    let mut out = String::new();
    for m in old {
        let who = match m.role {
            crate::llm::Role::User => "Consigne",
            crate::llm::Role::Assistant => "Agent",
            crate::llm::Role::Tool => "Résultat d'outil",
            crate::llm::Role::System => "Système",
        };
        if !m.content.trim().is_empty() {
            out.push_str(&format!("[{who}] {}\n", clip(&m.content, per)));
        }
        for c in &m.tool_calls {
            out.push_str(&format!("[Appel] {} {}\n", c.name, clip(&c.arguments.to_string(), per.min(500))));
        }
    }
    clip(&out, SUMMARY_INPUT_CHARS)
}

pub struct AgentRunner<'a> {
    pub llm: &'a dyn LlmClient,
    pub config: AgentConfig,
    pub tools: ToolRegistry,
    pub events: Option<UnboundedSender<AgentEvent>>,
    /// Si défini, le texte du modèle est transmis au fil de l'eau (affichage en direct).
    pub deltas: Option<UnboundedSender<String>>,
}

impl AgentRunner<'_> {
    /// Modèle des appels courts et sans outils (plan, résumés) : le modèle léger s'il est réglé.
    fn light(&self) -> &str {
        self.config.light_model.as_deref().map(str::trim).filter(|m| !m.is_empty()).unwrap_or(&self.config.model)
    }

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
        match self.chat_as(self.light(), &messages, Vec::new()).await {
            Ok(resp) => {
                let plan = resp.content;
                self.emit(&mut trace, AgentEvent::Plan { text: plan.clone() });
                messages.push(ChatMessage::assistant(&plan, vec![]));
                messages.push(ChatMessage::user("Exécute ce plan."));
            }
            // Plan refusé par le fournisseur : on s'en passe et on attaque directement la tâche.
            Err(CoreError::Refused(category)) => {
                tracing::warn!(%category, "plan step refused by the provider; running without a plan");
                messages.pop();
            }
            Err(e) => return Err(e),
        }

        let specs = self.tools.specs();
        // Dernier résultat de chaque appel (outil + arguments) : un appel répété à l'identique n'est pas renvoyé en entier.
        let mut seen: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut empty_retries = 0;
        let mut refusals = 0;
        let mut summary_failed = false;
        for iteration in 1..=self.config.max_iterations {
            // Résumé quand l'historique grossit ; à défaut (échec du résumé), troncature des plus anciens contenus.
            if !summary_failed {
                let before: usize = messages.iter().map(message_size).sum();
                match self.summarize_history(&mut messages).await {
                    Some(replaced) => {
                        let after: usize = messages.iter().map(message_size).sum();
                        let text = format!(
                            "Historique compacté : {replaced} anciens messages remplacés par un résumé ({} → {} jetons environ, soit {} % de moins).",
                            before / 4,
                            after / 4,
                            100 - (after * 100 / before.max(1)).min(100)
                        );
                        self.emit(&mut trace, AgentEvent::Compaction { text });
                    }
                    None => summary_failed = messages.iter().map(message_size).sum::<usize>() > SUMMARIZE_ABOVE_CHARS,
                }
            }
            compact_history(&mut messages);
            let resp = match self.chat(&messages, specs.clone()).await {
                Ok(resp) => resp,
                // Refus du fournisseur : une seule relance, avec une consigne neutre à la place de la dernière.
                Err(CoreError::Refused(category)) if refusals == 0 => {
                    refusals += 1;
                    tracing::warn!(iteration, %category, "provider refusal; retrying once with a neutral instruction");
                    if messages.last().is_some_and(|m| m.role == crate::llm::Role::User && m.content == REFLECT_PROMPT) {
                        messages.pop();
                    }
                    messages.push(ChatMessage::user(RESUME_PROMPT));
                    continue;
                }
                Err(e) => return Err(e),
            };

            // Réponse vide (certains modèles s'arrêtent après le plan) : on relance en demandant explicitement la réponse.
            if resp.tool_calls.is_empty() && resp.content.trim().is_empty() && empty_retries < 2 {
                empty_retries += 1;
                tracing::warn!(iteration, "empty model answer; asking for the final answer explicitly");
                messages.push(ChatMessage::user(EMPTY_PROMPT));
                continue;
            }

            // Aucun appel d'outil : réponse finale.
            if resp.tool_calls.is_empty() {
                // Une réponse restée vide n'est pas une réponse finale : elle n'est pas inscrite au journal.
                if !resp.content.trim().is_empty() {
                    self.emit(&mut trace, AgentEvent::Final { text: resp.content.clone() });
                }
                return Ok(RunOutcome { final_answer: resp.content, trace, iterations: iteration, completed: true });
            }

            if iteration > 1 && !resp.content.trim().is_empty() {
                self.emit(&mut trace, AgentEvent::Reflection { text: resp.content.clone() });
            }
            messages.push(ChatMessage::assistant(&resp.content, resp.tool_calls.clone()));

            // 2. Tool calls  3. Observe
            for call in &resp.tool_calls {
                self.emit(&mut trace, AgentEvent::ToolCall { name: call.name.clone(), arguments: call.arguments.clone() });
                let truncated = call.arguments.get(crate::llm::TRUNCATED_ARGS).and_then(Value::as_u64);
                let (output, is_error) = match self.tools.get(&call.name) {
                    // Arguments coupés avant la fin : l'outil n'est pas appelé, le modèle apprend quoi faire.
                    _ if truncated.is_some() => (
                        format!(
                            "Appel NON exécuté : les arguments de `{}` ont été coupés avant la fin ({} caractères reçus), car ta réponse \
                             dépassait la longueur maximale d'une sortie. Rien n'a été fait. Refais-le en plusieurs appels plus courts : \
                             pour un fichier, écris la première partie avec `fs_write`, puis ajoute chaque partie suivante avec \
                             `fs_write` et `append: true` (au plus 200 lignes par appel).",
                            call.name,
                            truncated.unwrap_or(0)
                        ),
                        true,
                    ),
                    Some(tool) => match tool.call(call.arguments.clone()).await {
                        Ok(o) => (o, false),
                        Err(e) => (e, true),
                    },
                    None => (format!("outil inconnu : {}", call.name), true),
                };
                self.emit(&mut trace, AgentEvent::Observation { name: call.name.clone(), output: output.clone(), is_error });
                let key = format!("{}|{}", call.name, call.arguments);
                let repeated = !is_error && output.chars().count() >= MIN_DEDUP_CHARS && seen.get(&key).is_some_and(|previous| *previous == output);
                let for_model = if repeated {
                    "Résultat identique à celui déjà obtenu plus haut pour le même appel : rien n'a changé depuis.".to_owned()
                } else {
                    limit_result(&output)
                };
                if !is_error {
                    seen.insert(key, output);
                }
                messages.push(ChatMessage::tool_result(&call.id, for_model));
            }

            // 4. Reflect
            messages.push(ChatMessage::user(REFLECT_PROMPT));
        }

        let text = "Nombre maximal d'itérations atteint sans réponse finale.".to_owned();
        self.emit(&mut trace, AgentEvent::Final { text: text.clone() });
        Ok(RunOutcome { final_answer: text, trace, iterations: self.config.max_iterations, completed: false })
    }

    /// Historique trop long : les anciens tours sont remplacés par un résumé rédigé par le modèle. Le début de la
    /// conversation change une fois, puis reste stable (le cache de contexte repart de là). `None` si rien n'a été fait, sinon le nombre de messages remplacés.
    async fn summarize_history(&self, messages: &mut Vec<ChatMessage>) -> Option<usize> {
        if messages.iter().map(message_size).sum::<usize>() <= SUMMARIZE_ABOVE_CHARS {
            return None;
        }
        let cut = summary_cut(messages)?;
        let prompt = transcript(&messages[2..cut]);
        let request = [ChatMessage::system(SUMMARY_SYSTEM), ChatMessage::user(&prompt)];
        // Pas d'outils ni de flux : le résumé n'est pas affiché comme une réponse de l'agent.
        let req = ChatRequest { model: self.light().to_owned(), temperature: 0.0, messages: request.to_vec(), tools: Vec::new() };
        match self.llm.chat(req).await {
            Ok(resp) if !resp.content.trim().is_empty() => {
                tracing::info!(replaced = cut - 2, "agent history summarized");
                let summary = ChatMessage::user(format!("# Résumé de ce qui a été fait jusqu'ici (historique compacté)\n{}\n\nPoursuis à partir de là sans refaire ce qui est déjà fait.", resp.content.trim()));
                messages.splice(2..cut, [summary]);
                Some(cut - 2)
            }
            Ok(_) => None,
            Err(e) => {
                tracing::warn!(error = %e, "history summary failed; falling back to truncation");
                None
            }
        }
    }

    async fn chat(&self, messages: &[ChatMessage], tools: Vec<ToolSpec>) -> CoreResult<crate::llm::ChatResponse> {
        self.chat_as(&self.config.model, messages, tools).await
    }

    async fn chat_as(&self, model: &str, messages: &[ChatMessage], tools: Vec<ToolSpec>) -> CoreResult<crate::llm::ChatResponse> {
        let req = ChatRequest { model: model.to_owned(), temperature: self.config.temperature, messages: messages.to_vec(), tools };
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

    #[test]
    fn long_results_keep_head_and_tail_and_say_how_to_get_the_rest() {
        let short = "a".repeat(MAX_RESULT_CHARS);
        assert_eq!(limit_result(&short), short);
        let long = format!("{}{}{}", "D".repeat(RESULT_HEAD_CHARS), "x".repeat(50_000), "F".repeat(RESULT_TAIL_CHARS));
        let cut = limit_result(&long);
        assert!(cut.starts_with(&"D".repeat(RESULT_HEAD_CHARS)));
        assert!(cut.ends_with(&"F".repeat(RESULT_TAIL_CHARS)));
        assert!(cut.contains("50000 caractères omis") && cut.contains("start_line"));
        assert!(cut.chars().count() < MAX_RESULT_CHARS + 400);
    }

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
            config: AgentConfig { model: "m".into(), temperature: 0.0, system_prompt: "sys".into(), max_iterations: max, light_model: None },
            tools,
            events: None,
            deltas: None,
        }
    }

    #[tokio::test]
    async fn long_history_is_summarized_without_splitting_tool_calls() {
        let llm = Scripted(Mutex::new(vec![resp("Objectif : X. Déjà fait : Y.", vec![])]));
        let big = "z".repeat(20_000);
        let mut msgs = vec![ChatMessage::system("sys"), ChatMessage::user("tâche")];
        for i in 0..12 {
            msgs.push(ChatMessage::assistant("", vec![ToolCall { id: i.to_string(), name: "echo".into(), arguments: json!({"i": i}) }]));
            msgs.push(ChatMessage::tool_result(i.to_string(), big.clone()));
        }
        let before = msgs.len();
        assert!(runner(&llm, 5).summarize_history(&mut msgs).await.is_some());
        assert!(msgs.len() < before);
        assert!(msgs[2].content.contains("Résumé de ce qui a été fait") && msgs[2].content.contains("Objectif : X"));
        // Le premier message gardé après le résumé n'est jamais un résultat d'outil orphelin.
        assert_ne!(msgs[3].role, crate::llm::Role::Tool);
        // Historique court : rien n'est résumé (le script serait épuisé s'il l'était).
        let mut short = vec![ChatMessage::system("sys"), ChatMessage::user("t")];
        assert!(runner(&llm, 5).summarize_history(&mut short).await.is_none());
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

    /// Refuse les `n` premiers appels (filtre de sécurité du fournisseur), puis répond.
    struct Refusing(Mutex<usize>);

    #[async_trait::async_trait]
    impl LlmClient for Refusing {
        async fn chat(&self, _req: ChatRequest) -> CoreResult<ChatResponse> {
            let mut left = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if *left > 0 {
                *left -= 1;
                return Err(CoreError::Refused("cyber".into()));
            }
            Ok(resp("done", vec![]))
        }
        async fn list_models(&self) -> CoreResult<Vec<String>> {
            Ok(vec![])
        }
    }

    #[tokio::test]
    async fn one_refusal_is_retried_then_the_run_completes() {
        // Plan refusé, puis une itération refusée : l'agent termine quand même.
        let out = runner(&Refusing(Mutex::new(2)), 5).run("t").await.unwrap_or_else(|e| panic!("run failed: {e}"));
        assert_eq!(out.final_answer, "done");
    }

    #[tokio::test]
    async fn repeated_refusals_fail_with_a_clear_reason() {
        let res = runner(&Refusing(Mutex::new(9)), 5).run("t").await;
        assert!(matches!(res, Err(CoreError::Refused(ref c)) if c == "cyber"));
    }

    #[test]
    fn old_bulky_results_are_shortened_but_recent_messages_and_pairing_stay() {
        let big = "x".repeat(50_000);
        let mut msgs = vec![ChatMessage::system("sys"), ChatMessage::user("tâche")];
        for i in 0..12 {
            let call = ToolCall { id: i.to_string(), name: "fs_write".into(), arguments: json!({"content": big}) };
            msgs.push(ChatMessage::assistant("", vec![call]));
            msgs.push(ChatMessage::tool_result(i.to_string(), big.clone()));
        }
        let n = msgs.len();
        compact_history(&mut msgs);
        assert_eq!(msgs.len(), n);
        assert_eq!(msgs[1].content, "tâche");
        assert!(msgs[3].content.len() < 1000 && msgs[3].content.contains("tronqué"));
        assert!(msgs[2].tool_calls[0].arguments.to_string().len() < 1000);
        assert_eq!(msgs[n - 1].content.len(), 50_000, "les derniers messages restent entiers");
    }

    #[tokio::test]
    async fn truncated_tool_call_is_not_executed_and_is_explained() {
        let cut = ToolCall { id: "1".into(), name: "echo".into(), arguments: json!({ crate::llm::TRUNCATED_ARGS: 42 }) };
        let llm = Scripted(Mutex::new(vec![resp("plan", vec![]), resp("", vec![cut]), resp("done", vec![])]));
        let out = runner(&llm, 5).run("t").await.unwrap_or_else(|e| panic!("run failed: {e}"));
        let seen = out.trace.iter().find_map(|e| match e {
            AgentEvent::Observation { output, is_error, .. } => Some((output.clone(), *is_error)),
            _ => None,
        });
        // `echo` aurait renvoyé ses arguments : ici c'est l'explication qui revient, en erreur.
        assert!(matches!(seen, Some((ref text, true)) if text.contains("append: true")));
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
