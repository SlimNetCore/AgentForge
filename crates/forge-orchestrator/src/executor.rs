//! Exécution d'un agent pour le compte de l'orchestrateur.

use std::path::PathBuf;

use async_trait::async_trait;
use forge_core::llm::build_client;
use forge_core::models::Agent;
use forge_core::models::{AgentOptions, AgentStep};
use crate::agent_tools::{AskTool, ConfirmTool, DelegateTool, ASK_PROMPT, ASK_TOOL, DELEGATE_PROMPT, DELEGATE_TOOL, MAX_DELEGATION_DEPTH};
use forge_core::llm::ToolSpec;
use forge_core::runtime::{AgentConfig, AgentEvent, AgentRunner, Tool, ToolRegistry};
use forge_core::secrets::{llm_key, SecretStore};
use forge_core::{CoreError, models::LlmProvider};
use forge_db::Db;
use forge_skills::{allowed_tools, compose_system_prompt, SkillLearner};

use crate::error::{OrchestratorError, OrchestratorResult};
use crate::events::{BusEvent, MessageBus};

const TIMEOUT_MESSAGE: &str = "délai maximal dépassé";

/// Modèle de secours de l'agent, s'il est complet et différent du modèle principal.
fn fallback_of(opts: &AgentOptions, agent: &Agent) -> Option<(LlmProvider, String)> {
    let provider = opts.fallback_provider?;
    let model = opts.fallback_model.as_deref().map(str::trim).filter(|m| !m.is_empty())?;
    (provider != agent.provider || model != agent.model).then(|| (provider, model.to_owned()))
}

/// L'échec vient-il du fournisseur (panne, clé, refus, délai, réponse vide) plutôt que du travail de l'agent ?
/// Une limite d'itérations ou un arrêt par l'utilisateur ne justifient pas de changer de modèle.
fn provider_failure(e: &OrchestratorError) -> bool {
    match e {
        OrchestratorError::Core(CoreError::Llm(_) | CoreError::Refused(_) | CoreError::Secret(_) | CoreError::SecretNotFound(_)) => true,
        OrchestratorError::Agent { message, .. } => message.starts_with(TIMEOUT_MESSAGE) || message.contains("empty answer"),
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub struct AgentRequest {
    pub task_id: String,
    pub agent: Agent,
    /// Consigne complète (tâche + sorties des agents précédents / retours de revue).
    pub input: String,
    /// Mode harnais : agents auxquels cet agent (le chef d'orchestre) peut déléguer, à la place de ses réglages.
    /// Il n'a alors pas de délai propre (c'est l'exécution entière) et ses délégués disposent de plus de tours.
    pub delegates: Option<Vec<String>>,
}

/// Fournit les outils (fichiers, Git, tickets, MR…) à chaque exécution : la configuration et les jetons
/// saisis dans l'application après le démarrage sont ainsi pris en compte sans redémarrer.
#[async_trait]
pub trait ToolProvider: Send + Sync {
    /// Outils de l'agent `agent_id` pour l'exécution `task_id` (chaque agent peut avoir ses propres connexions).
    async fn tools(&self, task_id: &str, agent_id: &str) -> ToolRegistry;
}

/// Nom de l'outil par lequel un agent consigne ses choix (affichés dans le suivi et le dashboard).
pub const DECISION_TOOL: &str = "record_decision";

/// Outil intégré : l'agent y note ses décisions autonomes. L'étape correspondante est
/// persistée par l'écrivain de trace (type « decision »), l'outil lui-même ne fait qu'accuser réception.
struct DecisionTool;

#[async_trait]
impl Tool for DecisionTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: DECISION_TOOL.into(),
            description: "Consigne une décision importante que tu prends de toi-même (choix de structure, de ton,                           hypothèse, correction majeure, option écartée) avec sa justification. Visible dans le suivi."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "decision": {"type": "string", "description": "Ce que tu as décidé"},
                    "rationale": {"type": "string", "description": "Pourquoi (et options écartées)"}
                },
                "required": ["decision"]
            }),
        }
    }

    async fn call(&self, args: serde_json::Value) -> Result<String, String> {
        if args.get("decision").and_then(|d| d.as_str()).is_none_or(|d| d.trim().is_empty()) {
            return Err("le champ `decision` est requis".into());
        }
        Ok("Décision consignée. Poursuis le travail sans attendre de réponse.".into())
    }
}

/// Outil par lequel un agent enregistre une note durable dans sa mémoire.
pub const MEMORY_TOOL: &str = "remember";

struct MemoryTool {
    db: Db,
    agent_id: String,
}

#[async_trait]
impl Tool for MemoryTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: MEMORY_TOOL.into(),
            description: "Enregistre une note durable dans ta mémoire : elle te sera rappelée à chaque future exécution. \
                          À réserver aux faits utiles plus tard (préférence de l'utilisateur, convention du projet, erreur à ne \
                          pas refaire). Une note = une phrase autonome et courte, valable pour d'autres tâches. N'y mets jamais le contenu, le \n                          déroulé ou le résultat de la tâche en cours (titres, noms de fichiers produits, « ça a fonctionné »). \n                          Dans le doute, ne note rien."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {"note": {"type": "string", "description": "Le fait à retenir, en une phrase"}},
                "required": ["note"]
            }),
        }
    }

    async fn call(&self, args: serde_json::Value) -> Result<String, String> {
        let note = args.get("note").and_then(|n| n.as_str()).map(str::trim).unwrap_or_default();
        if note.is_empty() {
            return Err("le champ `note` est requis".into());
        }
        if note.chars().count() > 600 {
            return Err("note trop longue : résume le fait en une ou deux phrases".into());
        }
        self.db.add_memory(&self.agent_id, note).await.map_err(|e| e.to_string())?;
        Ok("Note enregistrée dans ta mémoire.".into())
    }
}

/// Outil par lequel un agent note un fait pour tous les agents de son pipeline.
pub const SHARED_TOOL: &str = "share_memory";

struct SharedMemoryTool {
    db: Db,
    pipeline_id: String,
    author: String,
    task_id: String,
}

#[async_trait]
impl Tool for SharedMemoryTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: SHARED_TOOL.into(),
            description: "Enregistre une note dans la mémoire PARTAGÉE du pipeline : elle sera rappelée à TOUS les agents de l'équipe, \
                          dès maintenant et à chaque future exécution. À réserver aux faits qui servent à tes coéquipiers (convention \
                          du projet, contrainte découverte, décision qui engage la suite, piège à éviter). Une note = une phrase \
                          autonome et courte. N'y mets pas le résultat de ton travail (il leur est déjà transmis) ni un fait qui ne \
                          concerne que toi (utilise `remember`). Dans le doute, ne note rien."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {"note": {"type": "string", "description": "Le fait à partager, en une phrase"}},
                "required": ["note"]
            }),
        }
    }

    async fn call(&self, args: serde_json::Value) -> Result<String, String> {
        let note = args.get("note").and_then(|n| n.as_str()).map(str::trim).unwrap_or_default();
        if note.is_empty() {
            return Err("le champ `note` est requis".into());
        }
        if note.chars().count() > 600 {
            return Err("note trop longue : résume le fait en une ou deux phrases".into());
        }
        self.db.add_pipeline_memory(&self.pipeline_id, note, &self.author, Some(&self.task_id)).await.map_err(|e| e.to_string())?;
        Ok("Note enregistrée dans la mémoire partagée du pipeline.".into())
    }
}

/// Exécutions en cours de reprise, et agents dont l'état d'avancement a déjà été réinjecté (une fois par agent).
#[derive(Default)]
struct Resuming {
    tasks: std::collections::HashSet<String>,
    given: std::collections::HashSet<(String, String)>,
}

static RESUMING: std::sync::OnceLock<std::sync::Mutex<Resuming>> = std::sync::OnceLock::new();

fn resuming() -> std::sync::MutexGuard<'static, Resuming> {
    RESUMING.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Marque l'exécution comme reprise : un agent interrompu en plein travail reçoit ce qu'il avait déjà fait.
pub fn mark_resume(task_id: &str) {
    let mut r = resuming();
    r.tasks.insert(task_id.to_owned());
    r.given.retain(|(t, _)| t != task_id);
}

/// Fin de l'exécution : plus de reprise en cours pour cette tâche.
pub fn clear_resume(task_id: &str) {
    let mut r = resuming();
    r.tasks.remove(task_id);
    r.given.retain(|(t, _)| t != task_id);
}

/// Vrai (une seule fois par agent) si l'agent doit recevoir son état d'avancement.
fn take_resume(task_id: &str, agent_id: &str) -> bool {
    let mut r = resuming();
    r.tasks.contains(task_id) && r.given.insert((task_id.to_owned(), agent_id.to_owned()))
}

fn clip(s: &str, n: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > n { format!("{}…", one.chars().take(n).collect::<String>()) } else { one }
}

/// État d'avancement du dernier passage de l'agent s'il a été interrompu (sans réponse finale) : outils appelés,
/// résultats, décisions. `None` si l'agent avait terminé ou n'a rien fait.
fn progress_of(steps: &[AgentStep], agent_id: &str) -> Option<String> {
    let mine: Vec<&AgentStep> = steps.iter().filter(|s| s.agent_id == agent_id).collect();
    let start = mine.iter().rposition(|s| s.kind == "input")?;
    let turn = &mine[start..];
    if turn.iter().any(|s| s.kind == "final") {
        return None;
    }
    let mut lines: Vec<String> = Vec::new();
    for s in &turn[1..] {
        match s.kind.as_str() {
            "tool_call" => lines.push(format!("- {} {}", s.name.as_deref().unwrap_or("outil"), clip(&s.content, 160))),
            "observation" => {
                if let Some(last) = lines.last_mut() {
                    last.push_str(&format!(" → {}{}", if s.is_error { "ERREUR : " } else { "ok : " }, clip(&s.content, 140)));
                }
            }
            "decision" => lines.push(format!("- décision : {}", clip(&s.content, 200))),
            _ => {}
        }
    }
    if lines.is_empty() {
        return None;
    }
    let keep = lines.len().saturating_sub(40);
    Some(format!(
        "\n\n# Reprise après interruption\nTu avais déjà commencé cette tâche avant d'être interrompu. Voici ce que tu as déjà fait (étapes enregistrées{}) : ne le refais pas, vérifie au besoin l'état réel des fichiers, puis poursuis à partir de là.\n{}",
        if keep > 0 { format!(", les {keep} plus anciennes omises") } else { String::new() },
        lines[keep..].join("\n")
    ))
}

/// Nombre maximal de notes (les plus récentes) et de caractères rappelés dans le prompt.
const MEMORY_MAX_NOTES: usize = 40;
const MEMORY_MAX_CHARS: usize = 6000;

const MEMORY_PROMPT: &str = "\nTu as une mémoire persistante : quand tu apprends un fait utile pour de futures exécutions, \
note-le avec l'outil `remember`.";

const SHARED_PROMPT: &str = "\nLe pipeline a une mémoire partagée par toute l'équipe : quand tu apprends un fait utile aux autres agents, \
note-le avec l'outil `share_memory`.";

/// Règles que la plateforme ajoute aux instructions, selon ce que l'agent a le droit de faire.
pub(crate) fn platform_rules(can_decide: bool, can_remember: bool, can_share: bool, delegates: bool, asks: bool) -> String {
    let mut out = String::from(AUTONOMY_PROMPT);
    for (on, text) in [(can_decide, DECISION_PROMPT), (can_remember, MEMORY_PROMPT), (can_share, SHARED_PROMPT), (delegates, DELEGATE_PROMPT), (asks, ASK_PROMPT)] {
        if on {
            out.push_str(text);
        }
    }
    out
}

/// Bloc « Mémoire » du prompt, avec les limites de l'exécution.
pub(crate) fn memory_text(notes: &[String], shared: &[(String, String)]) -> String {
    crate::prompt::memory_block(notes, shared, MEMORY_MAX_NOTES, MEMORY_MAX_CHARS)
}

const AUTONOMY_PROMPT: &str = "# Autonomie
Tu travailles de façon autonome : personne ne répondra à tes questions pendant l'exécution. Ne demande jamais de confirmation ni de précision ; fais des hypothèses raisonnables et avance. Livre toujours le résultat COMPLET demandé dans ta réponse finale (par exemple tous les chapitres d'un livre, pas seulement un plan ni un résumé) et ne promets jamais une suite : termine le travail.";

const DECISION_PROMPT: &str = "
Dès que tu fais un choix important (structure, ton, hypothèse, correction majeure, option écartée), consigne-le avec l'outil `record_decision` (décision + justification) avant de poursuivre.";

/// Abstraction de l'exécution : l'implémentation de production appelle un LLM,
/// les tests injectent un exécuteur scripté.
#[async_trait]
pub trait AgentExecutor: Send + Sync {
    async fn execute(&self, req: AgentRequest) -> OrchestratorResult<String>;
}

/// Client du modèle pour les agents « abonnement personnel » (Claude Code) : sur un espace d'équipe, c'est l'abonnement
/// du membre qui a lancé l'exécution, relayé par son application. Une erreur est rendue telle quelle à l'agent :
/// il n'y a jamais de repli sur un autre abonnement ni sur un autre fournisseur.
#[async_trait]
pub trait PersonalLlm: Send + Sync {
    async fn client(&self, task_id: &str) -> Result<Box<dyn forge_core::llm::LlmClient>, String>;
}

/// Exécuteur de production : client LLM de l'agent + skills approuvés + outils + auto-apprentissage.
#[derive(Clone)]
pub struct LlmAgentExecutor {
    pub db: Db,
    pub secrets: SecretStore,
    pub tools: ToolRegistry,
    /// Si défini, remplace `tools` à chaque exécution.
    pub tool_provider: Option<std::sync::Arc<dyn ToolProvider>>,
    /// Si défini, les skills appris sont aussi écrits sous forme de fichiers `learned_skill_*.md`.
    pub skills_dir: Option<PathBuf>,
    /// Approuve automatiquement les skills appris (sinon : validation humaine dans le dashboard).
    pub auto_approve_skills: bool,
    /// Si défini, chaque étape de l'agent est aussi diffusée en direct.
    pub bus: Option<MessageBus>,
    /// Si défini, les agents peuvent poser des questions et demander confirmation à un humain.
    pub human: Option<std::sync::Arc<crate::human::HumanGate>>,
    /// Si défini, remplace le CLI local pour les agents « Claude Code (abonnement) » (espace d'équipe).
    pub personal: Option<std::sync::Arc<dyn PersonalLlm>>,
}

#[async_trait]
impl AgentExecutor for LlmAgentExecutor {
    async fn execute(&self, req: AgentRequest) -> OrchestratorResult<String> {
        self.execute_at(req, 0).await
    }
}

type BoxedRun<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = OrchestratorResult<String>> + Send + 'a>>;

impl LlmAgentExecutor {
    /// Exécute l'agent en appliquant ses options : délai maximal par tentative et reprises automatiques.
    /// `depth` est la profondeur de délégation (0 = agent lancé par le pipeline).
    pub fn execute_at(&self, req: AgentRequest, depth: u32) -> BoxedRun<'_> {
        Box::pin(async move {
            let mut req = req;
            let saved = if take_resume(&req.task_id, &req.agent.id) { self.db.list_steps(&req.task_id).await.ok() } else { None };
            if let Some(progress) = saved.as_deref().and_then(|steps| progress_of(steps, &req.agent.id)) {
                req.input.push_str(&progress);
            }
            // Débogueur : point d'arrêt ou pas à pas avant de lancer l'agent (la consigne peut y être corrigée).
            if let Some(human) = &self.human
                && !req.agent.id.is_empty()
                && let Err(message) = crate::debug::pause(&self.db, human, &mut req).await
            {
                return Err(OrchestratorError::Agent { agent: req.agent.name.clone(), message });
            }
            let req = req;
            let agent = &req.agent;
            if let Some(message) = self.budget_exceeded(&req.task_id).await {
                return Err(OrchestratorError::Agent { agent: agent.name.clone(), message });
            }
            let mut opts = if agent.id.is_empty() { AgentOptions::default() } else { self.db.agent_options(&agent.id).await.unwrap_or_default() };
            if let Some(delegates) = &req.delegates {
                // Chef d'orchestre d'un pipeline en mode harnais : il délègue à tout le pipeline ; son délai et ses
                // relances sont ceux de l'exécution entière (réglés par le moteur), pas ceux de l'agent.
                opts.delegates = delegates.clone();
                opts.ask_user = true;
                opts.timeout_secs = 0;
                opts.retries = 0;
            }
            // Nœud non-IA : exécution déterministe, sans modèle.
            if let Some(node) = opts.node.clone().filter(|_| req.delegates.is_none()) {
                return self.run_node(&req, &node, &opts).await;
            }
            // Sortie structurée : la réponse doit être un JSON conforme au schéma de l'agent, sinon il la corrige.
            let Some(schema) = crate::structured::schema_of(&opts).filter(|_| req.delegates.is_none()) else {
                return self.run_resilient(&req, depth, &opts).await;
            };
            let mut base = req.clone();
            base.input.push_str(&crate::structured::instruction(&schema));
            let mut current = base.clone();
            for round in 0..=crate::structured::MAX_CORRECTIONS {
                let out = self.run_resilient(&current, depth, &opts).await?;
                match crate::structured::check(&schema, &out) {
                    Ok(json) => return Ok(json),
                    Err(problems) if round < crate::structured::MAX_CORRECTIONS => {
                        self.note_step(&req.task_id, agent, "schema", &format!("Réponse non conforme au schéma de sortie :\n{problems}\n\nCorrection demandée à l'agent."), true).await;
                        current.input = crate::structured::correction(&base.input, &out, &problems);
                    }
                    Err(problems) => {
                        return Err(OrchestratorError::Agent {
                            agent: agent.name.clone(),
                            message: format!("réponse non conforme au schéma de sortie après {} correction(s) :\n{problems}", crate::structured::MAX_CORRECTIONS),
                        });
                    }
                }
            }
            Err(OrchestratorError::Internal("no attempt was made".into()))
        })
    }

    /// Exécute l'agent avec ses nouvelles tentatives, puis son modèle de secours si le fournisseur est en panne.
    async fn run_resilient(&self, req: &AgentRequest, depth: u32, opts: &AgentOptions) -> OrchestratorResult<String> {
        let agent = &req.agent;
        {
            let attempts = opts.retries.min(3) + 1;
            let mut last = None;
            for attempt in 1..=attempts {
                match self.run_timed(req, depth, opts).await {
                    Ok(out) => return Ok(out),
                    Err(e) => {
                        if attempt < attempts {
                            self.note_step(&req.task_id, agent, "retry", &format!("Tentative {attempt}/{attempts} en échec : {e}\n\nNouvelle tentative."), true).await;
                        }
                        last = Some(e);
                    }
                }
            }
            let last = last.unwrap_or_else(|| OrchestratorError::Internal("no attempt was made".into()));
            // Repli : le fournisseur de l'agent est en panne, on relance une fois sur le modèle de secours.
            let Some((provider, model)) = fallback_of(opts, agent).filter(|_| provider_failure(&last)) else { return Err(last) };
            self.note_step(
                &req.task_id,
                agent,
                "fallback",
                &format!("{} / {} ne répond pas : {last}\n\nRepli sur {} / {model}.", agent.provider.as_str(), agent.model, provider.as_str()),
                true,
            )
            .await;
            let mut alt = req.clone();
            alt.agent.provider = provider;
            alt.agent.model = model;
            // Le modèle léger appartient au fournisseur d'origine.
            let alt_opts = AgentOptions { light_model: None, ..opts.clone() };
            self.run_timed(&alt, depth, &alt_opts).await
        }
    }

    /// Exécute un nœud non-IA ; la consigne reçue et le résultat sont tracés comme pour un agent.
    async fn run_node(&self, req: &AgentRequest, node: &forge_core::models::NodeConfig, opts: &AgentOptions) -> OrchestratorResult<String> {
        let agent = &req.agent;
        self.note_step(&req.task_id, agent, "input", &req.input, false).await;
        // Dossier de travail des scripts : celui configuré dans les Réglages, sinon le dossier temporaire.
        let workdir = self
            .db
            .get_setting("workspace")
            .await
            .ok()
            .flatten()
            .and_then(|c| c.get("path").and_then(|p| p.as_str()).map(std::path::PathBuf::from))
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let attempts = opts.retries.min(3) + 1;
        let mut last = String::new();
        for attempt in 1..=attempts {
            match crate::nodes::run(node, &req.input, &workdir, opts.timeout_secs).await {
                Ok(out) => {
                    self.note_step(&req.task_id, agent, "final", &out, false).await;
                    return Ok(out);
                }
                Err(e) => {
                    if attempt < attempts {
                        self.note_step(&req.task_id, agent, "retry", &format!("Tentative {attempt}/{attempts} en échec : {e}\n\nNouvelle tentative."), true).await;
                    }
                    last = e;
                }
            }
        }
        self.note_step(&req.task_id, agent, "final", &last, true).await;
        Err(OrchestratorError::Agent { agent: agent.name.clone(), message: last })
    }

    /// Une tentative, bornée par le délai maximal de l'agent.
    async fn run_timed(&self, req: &AgentRequest, depth: u32, opts: &AgentOptions) -> OrchestratorResult<String> {
        let run = self.run_once(req, depth, opts);
        if opts.timeout_secs == 0 {
            return run.await;
        }
        match tokio::time::timeout(std::time::Duration::from_secs(opts.timeout_secs), run).await {
            Ok(r) => r,
            Err(_) => Err(OrchestratorError::Agent { agent: req.agent.name.clone(), message: format!("{TIMEOUT_MESSAGE} ({} s)", opts.timeout_secs) }),
        }
    }

    /// Étape ajoutée à la trace hors du déroulé normal de l'agent (reprise…).
    async fn note_step(&self, task_id: &str, agent: &Agent, kind: &str, content: &str, is_error: bool) {
        let step = AgentStep {
            id: forge_db::new_id(),
            task_id: task_id.to_owned(),
            agent_id: agent.id.clone(),
            seq: 0,
            kind: kind.into(),
            name: None,
            content: content.to_owned(),
            is_error,
            created_at: chrono::Utc::now(),
        };
        if let Err(e) = self.db.append_step(&step).await {
            tracing::warn!(error = %e, "failed to persist step");
        }
        if let Some(bus) = &self.bus {
            bus.publish(BusEvent::Step { step });
        }
    }

    /// Une tentative d'exécution de l'agent.
    async fn run_once(&self, req: &AgentRequest, depth: u32, opts: &AgentOptions) -> OrchestratorResult<String> {
        let agent = &req.agent;
        let llm: Box<dyn forge_core::llm::LlmClient> = match (&self.personal, agent.provider) {
            (Some(personal), LlmProvider::ClaudeCode) => personal.client(&req.task_id).await.map_err(|message| OrchestratorError::Agent { agent: agent.name.clone(), message })?,
            _ => {
                let api_key = match self.secrets.get(&llm_key(agent.provider.as_str())).await {
                    Ok(k) => Some(k),
                    Err(CoreError::SecretNotFound(_)) if matches!(agent.provider, LlmProvider::Ollama | LlmProvider::ClaudeCode) => None,
                    Err(e) => return Err(e.into()),
                };
                build_client(agent.provider, api_key, None)
            }
        };

        let skills = self.db.skills_for_agent(&agent.id).await?;
        let base_tools = match &self.tool_provider {
            Some(p) => p.tools(&req.task_id, &agent.id).await,
            None => self.tools.clone(),
        };
        let mut tools = match allowed_tools(&skills) {
            Some(allowed) => base_tools.restricted_to(&allowed),
            None => base_tools,
        };
        // Permissions propres à l'agent (réglées dans son éditeur) : s'ajoutent aux restrictions des skills.
        if let Ok(Some(allowed)) = self.db.agent_tools(&agent.id).await {
            tools = tools.restricted_to(&allowed);
        }
        // Garde-fous du pipeline : outils interdits retirés ; les autres seront audités (et masqués si demandé).
        let (guard, guard_pipeline) = crate::guard::Guardrails::load(&self.db, &req.task_id).await;
        let guard = std::sync::Arc::new(guard);
        tools = tools.without(&guard.blocked_tools);
        let audited: Vec<String> = tools.specs().into_iter().map(|s| s.name).collect();
        let mut plan_mode = false;
        // Assistant de la plateforme : il peut construire des pipelines (agents, skills, liens, réglages).
        if agent.id == crate::builder_tools::ASSISTANT_ID {
            let known = tools.specs().into_iter().map(|s| s.name).collect();
            let run = self.human.as_ref().map(|gate| crate::builder_tools::AssistantRun { task_id: req.task_id.clone(), agent_id: agent.id.clone(), gate: gate.clone() });
            crate::builder_tools::register(&mut tools, self.db.clone(), agent.provider, agent.model.clone(), known, run);
            // Mode plan au départ : plus aucun outil qui modifie (fichiers, commandes, git compris).
            // Une lecture impossible du mode vaut « plan » : dans le doute, rien ne s'écrit.
            if self.db.assistant_session_mode_for_task(&req.task_id).await.map_or(true, |m| m.as_deref() == Some("plan")) {
                let allowed: Vec<String> = crate::builder_tools::PLAN_MODE_TOOLS.iter().map(|n| (*n).to_owned()).collect();
                tools = tools.restricted_to(&allowed);
                plan_mode = true;
            } else {
                // Passer en plan en plein tour doit aussi couper fichiers, commandes et git.
                crate::builder_tools::guard_non_reading_tools(&mut tools, &self.db, &req.task_id);
            }
        }
        // Les décisions autonomes sont toujours disponibles (sauf Ollama : tous ses modèles ne gèrent pas les outils).
        let can_decide = agent.provider != LlmProvider::Ollama;
        if can_decide {
            tools.register(std::sync::Arc::new(DecisionTool));
        }
        // Mémoire persistante : rappel des notes dans le prompt, et outil pour en ajouter (agent enregistré uniquement).
        let notes = if agent.id.is_empty() { Vec::new() } else { self.db.list_memories(&agent.id).await.unwrap_or_default() };
        let can_remember = can_decide && !agent.id.is_empty() && self.db.get_agent(&agent.id).await.is_ok();
        if can_remember {
            tools.register(std::sync::Arc::new(MemoryTool { db: self.db.clone(), agent_id: agent.id.clone() }));
        }
        // Mémoire partagée du pipeline : lue par tous ses agents, écrite par ceux qui savent appeler un outil.
        let shared_notes = match &guard_pipeline {
            Some(pid) => self.db.list_pipeline_memories(pid).await.unwrap_or_default(),
            None => Vec::new(),
        };
        let can_share = can_decide && guard_pipeline.is_some();
        if let (true, Some(pid)) = (can_share, &guard_pipeline) {
            tools.register(std::sync::Arc::new(SharedMemoryTool { db: self.db.clone(), pipeline_id: pid.clone(), author: agent.name.clone(), task_id: req.task_id.clone() }));
        }
        // Options de l'agent : délégation à d'autres agents, question à l'humain, confirmation d'actions sensibles.
        let (mut delegating, mut asking) = (false, false);
        if can_decide {
            if depth < MAX_DELEGATION_DEPTH && !opts.delegates.is_empty() {
                let mut targets = Vec::new();
                for id in opts.delegates.iter().filter(|id| **id != agent.id) {
                    if let Ok(a) = self.db.get_agent(id).await {
                        targets.push(a);
                    }
                }
                if !targets.is_empty() {
                    let delegate = DelegateTool { executor: self.clone(), task_id: req.task_id.clone(), targets, depth, min_turns: if req.delegates.is_some() { 60 } else { 0 } };
                    if req.delegates.is_some() {
                        // Orchestrateur du mode harnais : délégation parallèle, fiches d'agents et liste de tâches en plus.
                        tools.register(std::sync::Arc::new(crate::agent_tools::ParallelDelegateTool { inner: delegate.clone() }));
                        tools.register(std::sync::Arc::new(crate::agent_tools::AgentInfoTool { db: self.db.clone(), agent_ids: opts.delegates.clone() }));
                        tools.register(std::sync::Arc::new(crate::agent_tools::TodoTool::default()));
                    }
                    tools.register(std::sync::Arc::new(delegate));
                    delegating = true;
                }
            }
            if let Some(gate) = &self.human {
                if opts.ask_user {
                    tools.register(std::sync::Arc::new(AskTool { gate: gate.clone(), task_id: req.task_id.clone(), agent_id: agent.id.clone() }));
                    asking = true;
                }
                // Accord humain : outils choisis sur l'agent, plus ceux imposés par les garde-fous du pipeline.
                let mut confirm = opts.confirm_tools.clone();
                confirm.extend(guard.confirm_tools.iter().filter(|t| !opts.confirm_tools.contains(t)).cloned());
                tools.wrap(&confirm, |inner| std::sync::Arc::new(ConfirmTool { inner, gate: gate.clone(), task_id: req.task_id.clone(), agent_id: agent.id.clone() }));
            }
        }
        // Journal d'audit et masquage : en dernier, pour voir aussi les refus d'un humain.
        tools.wrap(&audited, |inner| {
            std::sync::Arc::new(crate::guard::GuardTool {
                inner,
                guard: guard.clone(),
                db: self.db.clone(),
                task_id: req.task_id.clone(),
                pipeline_id: guard_pipeline.clone(),
                agent_id: agent.id.clone(),
                agent_name: agent.name.clone(),
            })
        });
        let memory_block = memory_text(
            &notes.into_iter().map(|n| n.content).collect::<Vec<_>>(),
            &shared_notes.into_iter().map(|n| (n.author, n.content)).collect::<Vec<_>>(),
        );
        // Variables `{{…}}` des instructions : date, agent, pipeline, tâche et sorties reçues.
        let pipeline_name = match &guard_pipeline {
            Some(pid) => self.db.get_pipeline(pid).await.ok().map(|p| p.name),
            None => None,
        };
        let (instructions, _) = crate::prompt::render(&agent.system_prompt, &crate::prompt::PromptContext { agent, pipeline: pipeline_name.as_deref(), input: Some(&req.input) });
        let instructions = if plan_mode { format!("{instructions}\n\n{}", crate::builder_tools::PLAN_MODE_PROMPT) } else { instructions };
        let pieces = crate::prompt::PromptPieces::new(agent, &instructions, platform_rules(can_decide, can_remember, can_share, delegating, asking), memory_block);
        // Trace détaillée : chaque étape est persistée (et diffusée) au fil de l'eau, même si l'agent échoue.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        // Entrée reçue par l'agent (tâche + sorties amont ou retours de revue), pour le suivi.
        let input_step = AgentStep {
            id: forge_db::new_id(),
            task_id: req.task_id.clone(),
            agent_id: agent.id.clone(),
            seq: 0,
            kind: "input".into(),
            name: None,
            content: req.input.clone(),
            is_error: false,
            created_at: chrono::Utc::now(),
        };
        if let Err(e) = self.db.append_step(&input_step).await {
            tracing::warn!(error = %e, "failed to persist agent input");
        }
        if let Some(bus) = &self.bus {
            bus.publish(BusEvent::Step { step: input_step });
        }
        let writer = {
            let (db, bus) = (self.db.clone(), self.bus.clone());
            let (task_id, agent_id) = (req.task_id.clone(), agent.id.clone());
            tokio::spawn(async move {
                let mut seq = 0_i64;
                while let Some(ev) = rx.recv().await {
                    // L'accusé de réception de l'outil de décision n'apporte rien au suivi.
                    if matches!(&ev, AgentEvent::Observation { name, is_error, .. } if name == DECISION_TOOL || ((name == MEMORY_TOOL || name == SHARED_TOOL) && !is_error)) {
                        continue;
                    }
                    seq += 1;
                    let (kind, name, content, is_error) = match ev {
                        AgentEvent::ToolCall { name, arguments } if name == ASK_TOOL => {
                            let field = |k: &str| arguments.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
                            let (question, context) = (field("question"), field("context"));
                            ("question", None, if context.is_empty() { question } else { format!("{question}\n\n{context}") }, false)
                        }
                        AgentEvent::Observation { name, output, is_error } if name == ASK_TOOL => ("answer", None, output, is_error),
                        AgentEvent::ToolCall { name, arguments } if name == DELEGATE_TOOL => {
                            let field = |k: &str| arguments.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
                            ("delegation", Some(field("agent")), field("task"), false)
                        }
                        AgentEvent::ToolCall { name, arguments } if name == MEMORY_TOOL => {
                            let note = arguments.get("note").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
                            ("memory", None, note, false)
                        }
                        AgentEvent::ToolCall { name, arguments } if name == SHARED_TOOL => {
                            let note = arguments.get("note").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
                            ("shared_memory", None, note, false)
                        }
                        AgentEvent::ToolCall { name, arguments } if name == DECISION_TOOL => {
                            let field = |k: &str| arguments.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
                            let (decision, why) = (field("decision"), field("rationale"));
                            let content = if why.is_empty() { decision } else { format!("{decision}

**Pourquoi :** {why}") };
                            ("decision", None, content, false)
                        }
                        AgentEvent::Plan { text } => ("plan", None, text, false),
                        AgentEvent::Reflection { text } => ("reflection", None, text, false),
                        AgentEvent::Compaction { text } => ("compaction", None, text, false),
                        AgentEvent::ToolCall { name, arguments } => (
                            "tool_call",
                            Some(name),
                            serde_json::to_string_pretty(&arguments).unwrap_or_else(|_| arguments.to_string()),
                            false,
                        ),
                        AgentEvent::Observation { name, output, is_error } => ("observation", Some(name), output, is_error),
                        AgentEvent::Final { text } => ("final", None, text, false),
                    };
                    let step = AgentStep {
                        id: forge_db::new_id(),
                        task_id: task_id.clone(),
                        agent_id: agent_id.clone(),
                        seq,
                        kind: kind.into(),
                        name,
                        content,
                        is_error,
                        created_at: chrono::Utc::now(),
                    };
                    if let Err(e) = db.append_step(&step).await {
                        tracing::warn!(error = %e, "failed to persist agent step");
                    }
                    if let Some(bus) = &bus {
                        bus.publish(BusEvent::Step { step });
                    }
                }
            })
        };
        // Texte en cours d'écriture : regroupé par courtes rafales pour ne pas noyer l'interface.
        let (delta_tx, streamer) = match &self.bus {
            Some(bus) => {
                let (dtx, mut drx) = tokio::sync::mpsc::unbounded_channel::<String>();
                let (bus, task_id, agent_id) = (bus.clone(), req.task_id.clone(), agent.id.clone());
                let handle = tokio::spawn(async move {
                    while let Some(mut text) = drx.recv().await {
                        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                        while let Ok(more) = drx.try_recv() {
                            text.push_str(&more);
                        }
                        bus.publish(BusEvent::Delta { task_id: task_id.clone(), agent_id: agent_id.clone(), text });
                    }
                });
                (Some(dtx), Some(handle))
            }
            None => (None, None),
        };
        let runner = AgentRunner {
            llm: llm.as_ref(),
            config: AgentConfig {
                model: agent.model.clone(),
                temperature: agent.temperature,
                system_prompt: compose_system_prompt(&pieces.base(), &skills),
                max_iterations: usize::try_from(agent.max_iterations).unwrap_or(10),
                light_model: opts.light_model.clone(),
            },
            tools,
            events: Some(tx),
            deltas: delta_tx,
        };
        let result = runner.run(&req.input).await;
        drop(runner);
        if let Some(h) = streamer {
            let _ = h.await;
        }
        // Laisse l'écrivain vider la file avant de rendre la main.
        let _ = writer.await;
        self.record_usage(&req.task_id, agent, llm.take_usage(), None).await;
        let outcome = result?;
        if !outcome.completed {
            return Err(OrchestratorError::Agent {
                agent: agent.name.clone(),
                message: "iteration limit reached without a final answer".into(),
            });
        }

        if outcome.final_answer.trim().is_empty() {
            return Err(OrchestratorError::Agent {
                agent: agent.name.clone(),
                message: "the model returned an empty answer".into(),
            });
        }

        // Auto-apprentissage en arrière-plan : c'est un appel au modèle de plus, qui ne doit ni retarder la fin
        // de l'agent (passage au vert, agent suivant) ni faire échouer la tâche.
        // La réponse transmise aux agents suivants ne porte ni secret ni donnée personnelle si le pipeline le demande.
        let (final_answer, masked) = guard.redact(&outcome.final_answer);
        if masked > 0 {
            self.note_step(&req.task_id, agent, "guard", &format!("{masked} secret(s) ou donnée(s) personnelle(s) masqué(s) dans la réponse de l'agent."), false).await;
        }
        let (this, agent, task_id, input) = (self.clone(), agent.clone(), req.task_id.clone(), req.input.clone());
        tokio::spawn(async move {
            let learner = SkillLearner { llm: llm.as_ref(), model: agent.model.clone() };
            match learner.distill(&input, &outcome).await {
                Ok(Some(manifest)) => {
                    if let Err(e) =
                        SkillLearner::persist(&this.db, &agent.id, &manifest, this.auto_approve_skills, this.skills_dir.as_deref()).await
                    {
                        tracing::warn!(agent = %agent.name, error = %e, "failed to persist learned skill");
                    }
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(agent = %agent.name, error = %e, "skill distillation failed"),
            }
            this.record_usage(&task_id, &agent, llm.take_usage(), Some("apprentissage de skill")).await;
        });
        Ok(final_answer)
    }
}

/// Consommation enregistrée dans une étape « usage » (contenu JSON).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct UsageRecord {
    pub provider: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Coût en dollars si un tarif est configuré pour ce modèle.
    pub cost_usd: Option<f64>,
    /// Jetons d'entrée (équivalent plein tarif) que le cache de prompt a évité de facturer.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_saved_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_saved_usd: Option<f64>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl LlmAgentExecutor {
    /// Tarif ($ par million de jetons : entrée, sortie) du modèle, d'après le réglage `pricing`
    /// (`{"rules": [{"prefix": "claude-sonnet", "input": 3, "output": 15}]}`) ; le préfixe le plus long l'emporte.
    async fn price_of(&self, model: &str) -> Option<(f64, f64)> {
        let cfg = self.db.get_setting("pricing").await.ok().flatten()?;
        cfg.get("rules")?
            .as_array()?
            .iter()
            .filter_map(|r| {
                let prefix = r.get("prefix")?.as_str()?.trim();
                (!prefix.is_empty() && model.starts_with(prefix)).then_some(())?;
                Some((prefix.len(), r.get("input")?.as_f64()?, r.get("output")?.as_f64()?))
            })
            .max_by_key(|(len, _, _)| *len)
            .map(|(_, i, o)| (i, o))
    }

    async fn record_usage(&self, task_id: &str, agent: &Agent, usage: forge_core::llm::Usage, label: Option<&str>) {
        if usage.input_tokens == 0 && usage.output_tokens == 0 {
            return;
        }
        let price = self.price_of(&agent.model).await;
        let cost_usd = price.map(|(i, o)| (usage.input_tokens as f64 * i + usage.output_tokens as f64 * o) / 1_000_000.0);
        let record = UsageRecord {
            provider: agent.provider.as_str().to_owned(),
            model: agent.model.clone(),
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cost_usd,
            cache_saved_tokens: usage.cache_saved_tokens,
            cache_saved_usd: price.filter(|_| usage.cache_saved_tokens > 0).map(|(i, _)| usage.cache_saved_tokens as f64 * i / 1_000_000.0),
        };
        let step = AgentStep {
            id: forge_db::new_id(),
            task_id: task_id.to_owned(),
            agent_id: agent.id.clone(),
            seq: 100_000,
            kind: "usage".into(),
            name: label.map(str::to_owned),
            content: serde_json::to_string(&record).unwrap_or_default(),
            is_error: false,
            created_at: chrono::Utc::now(),
        };
        if let Err(e) = self.db.append_step(&step).await {
            tracing::warn!(error = %e, "failed to persist usage");
        }
        if let Some(bus) = &self.bus {
            bus.publish(BusEvent::Step { step });
        }
    }

    /// Message d'erreur si le budget de l'exécution (réglage `quotas`) est déjà dépassé.
    async fn budget_exceeded(&self, task_id: &str) -> Option<String> {
        let quotas = self.db.get_setting("quotas").await.ok().flatten().unwrap_or_default();
        // Le budget propre au pipeline (réglage `pipeline_mode:<id>`) remplace celui des Réglages quand il est défini.
        let own = match self.db.get_task(task_id).await.ok().and_then(|t| t.pipeline_id) {
            Some(pid) => self.db.get_setting(&format!("pipeline_mode:{pid}")).await.ok().flatten().unwrap_or_default(),
            None => serde_json::Value::Null,
        };
        let tokens_of = |v: &serde_json::Value, k: &str| v.get(k).and_then(serde_json::Value::as_u64).filter(|n| *n > 0);
        let cost_of = |v: &serde_json::Value, k: &str| v.get(k).and_then(serde_json::Value::as_f64).filter(|n| *n > 0.0);
        let max_tokens = tokens_of(&own, "budget_tokens").or_else(|| tokens_of(&quotas, "max_tokens_per_run"));
        let max_cost = cost_of(&own, "budget_cost").or_else(|| cost_of(&quotas, "max_cost_per_run"));
        if max_tokens.is_none() && max_cost.is_none() {
            return None;
        }
        let (mut tokens, mut cost) = (0_u64, 0.0_f64);
        for s in self.db.list_steps(task_id).await.ok()?.iter().filter(|s| s.kind == "usage") {
            if let Ok(u) = serde_json::from_str::<UsageRecord>(&s.content) {
                tokens += u.input_tokens + u.output_tokens;
                cost += u.cost_usd.unwrap_or(0.0);
            }
        }
        if let Some(max) = max_tokens.filter(|max| tokens >= *max) {
            return Some(format!("budget de jetons dépassé pour cette exécution ({tokens} consommés, limite {max})"));
        }
        if let Some(max) = max_cost.filter(|max| cost >= *max) {
            return Some(format!("budget de coût dépassé pour cette exécution ({cost:.2} $ consommés, limite {max:.2} $)"));
        }
        None
    }
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    fn agent() -> Agent {
        Agent { version: 1,
            id: "a".into(),
            name: "dev".into(),
            role: String::new(),
            system_prompt: String::new(),
            provider: LlmProvider::Anthropic,
            model: "grand".into(),
            temperature: 0.0,
            max_iterations: 5,
            pos_x: 0.0,
            pos_y: 0.0,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn fallback_needs_a_complete_and_different_model() {
        let a = agent();
        let with = |p: Option<LlmProvider>, m: Option<&str>| AgentOptions { fallback_provider: p, fallback_model: m.map(str::to_owned), ..AgentOptions::default() };
        assert_eq!(fallback_of(&with(None, Some("x")), &a), None);
        assert_eq!(fallback_of(&with(Some(LlmProvider::OpenAi), Some("  ")), &a), None);
        assert_eq!(fallback_of(&with(Some(LlmProvider::Anthropic), Some("grand")), &a), None);
        assert_eq!(fallback_of(&with(Some(LlmProvider::Anthropic), Some("petit")), &a), Some((LlmProvider::Anthropic, "petit".to_owned())));
        assert_eq!(fallback_of(&with(Some(LlmProvider::OpenAi), Some(" gpt ")), &a), Some((LlmProvider::OpenAi, "gpt".to_owned())));
    }

    #[test]
    fn only_provider_failures_trigger_the_fallback() {
        let agent_err = |m: &str| OrchestratorError::Agent { agent: "dev".into(), message: m.into() };
        assert!(provider_failure(&OrchestratorError::Core(CoreError::Llm("503".into()))));
        assert!(provider_failure(&OrchestratorError::Core(CoreError::SecretNotFound("k".into()))));
        assert!(provider_failure(&OrchestratorError::Core(CoreError::Refused("safety".into()))));
        assert!(provider_failure(&agent_err("délai maximal dépassé (30 s)")));
        assert!(provider_failure(&agent_err("the model returned an empty answer")));
        assert!(!provider_failure(&agent_err("iteration limit reached without a final answer")));
        assert!(!provider_failure(&agent_err("exécution arrêtée au point d'arrêt")));
        assert!(!provider_failure(&OrchestratorError::Cancelled));
    }
}
