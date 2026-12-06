//! Moteur d'exécution d'un pipeline : niveaux parallèles, boucles de revue bornées,
//! validation humaine, annulation et reprise (les agents déjà terminés ne sont pas rejoués).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use chrono::{DateTime, Utc};
use forge_core::models::{Agent, AgentMessage, AgentStep, MessageKind, NodeConfig, Task, TaskStatus};
use forge_db::Db;
use futures_util::future::join_all;
use serde::Serialize;
use serde_json::json;
use tokio::sync::{oneshot, Notify, Semaphore};
use tokio::task::JoinSet;
use ts_rs::TS;

use crate::error::{OrchestratorError, OrchestratorResult};
use crate::events::{BusEvent, MessageBus};
use crate::executor::{AgentExecutor, AgentRequest};
use crate::graph::{condition_holds, split_items, LoopMode, PipelineGraph, ReviewLink};

/// Identité de l'orchestrateur du mode harnais : un agent virtuel, absent de la liste des agents de l'utilisateur.
pub const ORCHESTRATOR_ID: &str = "platform-orchestrator";
pub const ORCHESTRATOR_NAME: &str = "Orchestrateur AgentForge";

struct RunCtx {
    task_id: String,
    input: String,
    graph: PipelineGraph,
    agents: HashMap<String, Agent>,
}

impl RunCtx {
    fn agent(&self, id: &str) -> OrchestratorResult<&Agent> {
        self.agents.get(id).ok_or_else(|| OrchestratorError::Internal(format!("unknown agent {id}")))
    }
}

enum Verdict {
    Approved,
    Rejected(String),
}

/// Première ligne « APPROVED » => approuvé ; tout le reste (y compris une réponse ambiguë)
/// est un rejet, par prudence.
fn parse_verdict(text: &str) -> Verdict {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_uppercase();
    if first.starts_with("APPROVED") || first.starts_with("APPROUV") {
        Verdict::Approved
    } else {
        Verdict::Rejected(text.trim().to_owned())
    }
}

fn summarize(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let mut s: String = line.chars().take(120).collect();
    if line.chars().count() > 120 {
        s.push('…');
    }
    s
}

/// Décision d'un humain sur un lien « validation ».
#[derive(Debug, Clone)]
pub enum HumanDecision {
    /// Laisse passer la sortie ; `edited` la remplace si l'humain l'a corrigée.
    Approve { edited: Option<String> },
    /// Renvoie l'agent amont au travail avec ces retours.
    Reject { feedback: String },
}

/// Validation humaine en attente (le pipeline est en pause sur ce lien).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct PendingApproval {
    pub task_id: String,
    pub from_agent_id: String,
    pub to_agent_id: String,
    /// Sortie de l'agent amont soumise à validation.
    pub content: String,
    #[ts(type = "string")]
    pub requested_at: DateTime<Utc>,
}

/// Signal d'annulation d'une exécution.
struct RunControl {
    cancelled: AtomicBool,
    notify: Notify,
}

impl RunControl {
    async fn wait(&self) {
        if !self.cancelled.load(Ordering::SeqCst) {
            self.notify.notified().await;
        }
    }
}

type ApprovalSlot = (PendingApproval, oneshot::Sender<HumanDecision>);

pub struct Orchestrator {
    db: Db,
    executor: Arc<dyn AgentExecutor>,
    bus: MessageBus,
    /// Borne le nombre de pipelines exécutés simultanément.
    permits: Arc<Semaphore>,
    /// Exécutions en cours, par tâche.
    runs: Mutex<HashMap<String, Arc<RunControl>>>,
    /// Validations humaines en attente, par (tâche, agent amont).
    approvals: Mutex<HashMap<(String, String), ApprovalSlot>>,
    /// Exécutions lancées par un nœud « sous-pipeline » : tâche enfant → tâche parente.
    parents: Mutex<HashMap<String, String>>,
    me: Weak<Self>,
}

/// Profondeur maximale d'imbrication des sous-pipelines.
const MAX_NESTING: usize = 5;

type BoxedTask = std::pin::Pin<Box<dyn std::future::Future<Output = OrchestratorResult<Task>> + Send>>;

/// Si le nœud parent est interrompu (arrêt, échec d'une branche voisine), l'exécution enfant l'est aussi :
/// elle ne doit pas rester « en cours » pour toujours.
struct ChildRun {
    orch: Arc<Orchestrator>,
    child: String,
    finished: bool,
}

impl Drop for ChildRun {
    fn drop(&mut self) {
        lock(&self.orch.parents).remove(&self.child);
        if self.finished {
            return;
        }
        lock(&self.orch.runs).remove(&self.child);
        let (orch, child) = (self.orch.clone(), self.child.clone());
        tokio::spawn(async move {
            if let Err(e) = orch.db.finish_task(&child, TaskStatus::Cancelled, None, Some("Exécution parente arrêtée.")).await {
                tracing::warn!(task = %child, error = %e, "sous-pipeline non marqué comme arrêté");
            }
            orch.bus.publish(BusEvent::TaskFinished { task_id: child, status: TaskStatus::Cancelled });
        });
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // Un verrou empoisonné ne protège que des tables simples : on continue avec leur contenu.
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Orchestrator {
    pub fn new(db: Db, executor: Arc<dyn AgentExecutor>, bus: MessageBus, max_concurrent_pipelines: usize) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            db,
            executor,
            bus,
            permits: Arc::new(Semaphore::new(max_concurrent_pipelines.max(1))),
            runs: Mutex::new(HashMap::new()),
            approvals: Mutex::new(HashMap::new()),
            parents: Mutex::new(HashMap::new()),
            me: me.clone(),
        })
    }

    pub fn bus(&self) -> &MessageBus {
        &self.bus
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Enregistre une tâche `pending` pour un pipeline actif (sans l'exécuter).
    pub async fn create_task(
        &self,
        pipeline_id: &str,
        title: &str,
        external_ref: Option<String>,
        input: &str,
    ) -> OrchestratorResult<Task> {
        let pipeline = self.db.get_pipeline(pipeline_id).await?;
        if !pipeline.enabled {
            return Err(OrchestratorError::Disabled(pipeline.name));
        }
        let task = self
            .db
            .create_task(&Task {
                id: String::new(),
                pipeline_id: Some(pipeline_id.to_owned()),
                agent_id: None,
                title: title.to_owned(),
                external_ref,
                status: TaskStatus::Pending,
                input: json!({"input": input}),
                output: None,
                error: None,
                created_at: Utc::now(),
                finished_at: None,
            })
            .await?;
        // La version du pipeline utilisée est notée : on saura quelle configuration a produit ce résultat.
        if let Err(e) = self.db.record_task_version(&task.id, pipeline_id).await {
            tracing::warn!(task = %task.id, error = %e, "version du pipeline non enregistrée");
        }
        Ok(task)
    }

    /// Crée puis exécute la tâche.
    pub async fn run_pipeline(
        self: &Arc<Self>,
        pipeline_id: &str,
        title: &str,
        external_ref: Option<String>,
        input: &str,
    ) -> OrchestratorResult<Task> {
        let task = self.create_task(pipeline_id, title, external_ref, input).await?;
        self.execute_task(&task).await
    }

    /// Tâche d'essai d'un agent seul (banc d'essai), sans pipeline.
    pub async fn create_agent_task(&self, agent: &Agent, title: &str, input: &str) -> OrchestratorResult<Task> {
        Ok(self
            .db
            .create_task(&Task {
                id: String::new(),
                pipeline_id: None,
                // Les agents virtuels (assistant, orchestrateur) n'existent pas en base : pas de clé étrangère.
                agent_id: (!agent.id.is_empty() && agent.id != crate::builder_tools::ASSISTANT_ID && agent.id != ORCHESTRATOR_ID).then(|| agent.id.clone()),
                title: title.to_owned(),
                external_ref: None,
                status: TaskStatus::Pending,
                input: json!({"input": input}),
                output: None,
                error: None,
                created_at: Utc::now(),
                finished_at: None,
            })
            .await?)
    }

    /// Exécute `agent` (configuration fournie, éventuellement un brouillon) sur la consigne de la tâche.
    pub async fn execute_agent_task(self: &Arc<Self>, task: &Task, agent: Agent) -> OrchestratorResult<Task> {
        let control = Arc::new(RunControl { cancelled: AtomicBool::new(false), notify: Notify::new() });
        lock(&self.runs).insert(task.id.clone(), control.clone());
        let input = task.input.get("input").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
        let (name, agent_id) = (agent.name.clone(), agent.id.clone());

        let run = async {
            self.db.finish_task(&task.id, TaskStatus::Running, None, None).await?;
            self.bus.publish(BusEvent::NodeStarted { task_id: task.id.clone(), agent_id: agent_id.clone() });
            let out = self.executor.execute(AgentRequest { task_id: task.id.clone(), agent, input, delegates: None }).await;
            self.bus.publish(BusEvent::NodeFinished { task_id: task.id.clone(), agent_id: agent_id.clone(), success: out.is_ok() });
            out
        };
        let result = tokio::select! {
            r = run => r,
            () = control.wait() => Err(OrchestratorError::Cancelled),
        };
        lock(&self.runs).remove(&task.id);

        let status = match result {
            Ok(out) => {
                self.db.finish_task(&task.id, TaskStatus::Succeeded, Some(&json!({"outputs": {name: out}})), None).await?;
                TaskStatus::Succeeded
            }
            Err(OrchestratorError::Cancelled) => {
                self.db.finish_task(&task.id, TaskStatus::Cancelled, None, Some("Exécution arrêtée par l'utilisateur.")).await?;
                TaskStatus::Cancelled
            }
            Err(e) => {
                self.db.finish_task(&task.id, TaskStatus::Failed, None, Some(&e.to_string())).await?;
                TaskStatus::Failed
            }
        };
        self.bus.publish(BusEvent::TaskFinished { task_id: task.id.clone(), status });
        Ok(self.db.get_task(&task.id).await?)
    }

    /// Demande l'arrêt d'une exécution en cours ; `false` si la tâche ne tourne pas.
    pub fn cancel(&self, task_id: &str) -> bool {
        let Some(control) = lock(&self.runs).get(task_id).cloned() else { return false };
        control.cancelled.store(true, Ordering::SeqCst);
        control.notify.notify_one();
        true
    }

    pub fn is_running(&self, task_id: &str) -> bool {
        lock(&self.runs).contains_key(task_id)
    }

    /// Validations humaines en attente (toutes tâches).
    pub fn pending_approvals(&self) -> Vec<PendingApproval> {
        let mut v: Vec<PendingApproval> = lock(&self.approvals).values().map(|(p, _)| p.clone()).collect();
        v.sort_by_key(|p| p.requested_at);
        v
    }

    /// Transmet la décision humaine au pipeline en pause ; `false` si rien n'attendait.
    pub fn decide(&self, task_id: &str, from_agent_id: &str, decision: HumanDecision) -> bool {
        let slot = lock(&self.approvals).remove(&(task_id.to_owned(), from_agent_id.to_owned()));
        slot.is_some_and(|(_, tx)| tx.send(decision).is_ok())
    }

    /// Reprend une tâche échouée ou annulée. Les agents déjà terminés gardent leur sortie ;
    /// avec `from_agent`, cet agent et tous ceux qui en dépendent sont rejoués.
    pub async fn resume_task(self: &Arc<Self>, task_id: &str, from_agent: Option<&str>) -> OrchestratorResult<Task> {
        let task = self.db.get_task(task_id).await?;
        if self.is_running(task_id) {
            return Err(OrchestratorError::Internal("task is already running".into()));
        }
        if let Some(from) = from_agent {
            let pipeline_id =
                task.pipeline_id.as_deref().ok_or_else(|| OrchestratorError::Internal("task has no pipeline".into()))?;
            let graph = PipelineGraph::build(&self.db.list_pipeline_agents(pipeline_id).await?, &self.db.list_edges(pipeline_id).await?)?;
            self.db.delete_node_outputs(task_id, &graph.descendants(from)).await?;
        }
        crate::executor::mark_resume(task_id);
        self.execute_task(&task).await
    }

    /// Exécute une tâche existante ; son statut final (réussite, échec, annulation) est toujours persisté.
    pub async fn execute_task(self: &Arc<Self>, task: &Task) -> OrchestratorResult<Task> {
        let control = Arc::new(RunControl { cancelled: AtomicBool::new(false), notify: Notify::new() });
        {
            let mut runs = lock(&self.runs);
            if runs.contains_key(&task.id) {
                return Err(OrchestratorError::Internal("task is already running".into()));
            }
            runs.insert(task.id.clone(), control.clone());
        }

        let run = async {
            // Un sous-pipeline tourne sous le jeton de son parent : en demander un autre bloquerait tout
            // dès que la limite d'exécutions simultanées est atteinte.
            let nested = lock(&self.parents).contains_key(&task.id);
            let _permit = if nested { None } else { Some(self.permits.acquire().await.map_err(|e| OrchestratorError::Internal(e.to_string()))?) };
            self.db.finish_task(&task.id, TaskStatus::Running, None, None).await?;
            if let Some(outputs) = self.run_harness(task).await? {
                return Ok(outputs);
            }
            let outputs = self.run_graph(task, None).await?;
            self.pursue_goal(task, outputs).await
        };
        // L'annulation abandonne le futur d'exécution : les agents en cours (JoinSet) sont interrompus.
        let result = tokio::select! {
            r = run => r,
            () = control.wait() => Err(OrchestratorError::Cancelled),
        };
        lock(&self.runs).remove(&task.id);
        crate::executor::clear_resume(&task.id);
        crate::debug::clear(&task.id);
        lock(&self.approvals).retain(|(t, _), _| t != &task.id);

        let status = match result {
            Ok(outputs) => {
                self.db.finish_task(&task.id, TaskStatus::Succeeded, Some(&json!({"outputs": outputs})), None).await?;
                TaskStatus::Succeeded
            }
            Err(OrchestratorError::Cancelled) => {
                self.db.finish_task(&task.id, TaskStatus::Cancelled, None, Some("Exécution arrêtée par l'utilisateur.")).await?;
                TaskStatus::Cancelled
            }
            Err(e) => {
                tracing::warn!(task = %task.id, error = %e, "pipeline failed");
                self.db.finish_task(&task.id, TaskStatus::Failed, None, Some(&e.to_string())).await?;
                TaskStatus::Failed
            }
        };
        self.bus.publish(BusEvent::TaskFinished { task_id: task.id.clone(), status });
        Ok(self.db.get_task(&task.id).await?)
    }

    /// Mode harnais (réglage `pipeline_mode:<id>` : `{mode: "harness", model_from, max_turns, max_minutes}`). La
    /// plateforme elle-même devient le chef d'orchestre : elle lit le pipeline (agents, rôles, skills, liens), repère
    /// ses points d'entrée et de sortie, puis pilote le travail comme Claude Code ou OpenCode : elle délègue aux agents
    /// du pipeline (en parallèle quand les tâches sont indépendantes), vérifie elle-même avec ses outils, renvoie le
    /// travail refusé en correction, et continue jusqu'à ce que tout soit fait. Les objectifs viennent des skills.
    /// Renvoie `None` si le pipeline n'est pas en mode harnais.
    async fn run_harness(self: &Arc<Self>, task: &Task) -> OrchestratorResult<Option<HashMap<String, String>>> {
        use forge_core::models::EdgeKind;
        let Some(pipeline_id) = task.pipeline_id.as_deref() else { return Ok(None) };
        let cfg = self.db.get_setting(&format!("pipeline_mode:{pipeline_id}")).await?.unwrap_or_default();
        if cfg.get("mode").and_then(|v| v.as_str()) != Some("harness") {
            return Ok(None);
        }
        let pipeline = self.db.get_pipeline(pipeline_id).await?;
        let node_ids = self.db.list_pipeline_agents(pipeline_id).await?;
        let edges = self.db.list_edges(pipeline_id).await?;
        let graph = PipelineGraph::build(&node_ids, &edges)?;
        if node_ids.is_empty() {
            return Err(OrchestratorError::InvalidGraph("pipeline has no agents".into()));
        }
        let mut agents = Vec::new();
        for id in graph.agent_ids() {
            agents.push(self.db.get_agent(id).await?);
        }
        let name_of = |id: &str| agents.iter().find(|a| a.id == id).map_or_else(|| "?".to_owned(), |a| a.name.clone());

        // Points d'entrée : agents que personne n'alimente (hors relecteurs, qui n'agissent que dans une boucle de revue).
        let reviewers: std::collections::HashSet<&str> =
            edges.iter().filter(|e| e.kind.is_loop_like()).map(|e| e.to_agent_id.as_str()).collect();
        let entries: Vec<String> = graph
            .agent_ids()
            .iter()
            .filter(|id| graph.predecessors(id).is_empty() && !reviewers.contains(id.as_str()))
            .map(|id| name_of(id))
            .collect();
        let exits: Vec<String> =
            graph.agent_ids().iter().filter(|id| graph.is_sink(id) && !reviewers.contains(id.as_str())).map(|id| name_of(id)).collect();

        let mut roster = Vec::new();
        for a in &agents {
            let skills = self.db.skills_for_agent(&a.id).await.unwrap_or_default();
            let skills = if skills.is_empty() {
                String::new()
            } else {
                format!(" — skills : {}", skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", "))
            };
            roster.push(format!("- « {} » ({}, {}) : {}{skills}", a.name, a.provider.as_str(), a.model, a.role.chars().take(200).collect::<String>()));
        }
        let flow: Vec<String> = edges
            .iter()
            .map(|e| {
                let what = match e.kind {
                    EdgeKind::Delegation => "puis".to_owned(),
                    EdgeKind::Parallel => "en parallèle de".to_owned(),
                    EdgeKind::Review => format!(
                        "est relu par (boucle de revue, {} tours maximum ; verdict APPROVED ou REJECTED en première ligne)",
                        e.max_iterations
                    ),
                    EdgeKind::Loop => format!(
                        "travaille en boucle avec (« {} » traite la production, l'auteur la reprend ; au plus {} tours, arrêt dès que la réponse remplit : {})",
                        name_of(&e.to_agent_id),
                        e.max_iterations,
                        e.condition.as_deref().filter(|c| !c.trim().is_empty()).unwrap_or("APPROVED en première ligne")
                    ),
                    EdgeKind::Dialogue => format!(
                        "dialogue avec (échange à deux sens, {} tours maximum{})",
                        e.max_iterations,
                        e.condition.as_deref().filter(|c| !c.trim().is_empty()).map(|c| format!(", arrêt dès que la réponse remplit : {c}")).unwrap_or_default()
                    ),
                    EdgeKind::Approval => "puis, après validation de l'utilisateur,".to_owned(),
                    EdgeKind::Map => "puis, une fois par élément de sa liste,".to_owned(),
                };
                let cond = e
                    .condition
                    .as_deref()
                    .filter(|c| !c.trim().is_empty() && !e.kind.is_loop_like())
                    .map(|c| format!(" [seulement si : {c}]"))
                    .unwrap_or_default();
                format!("- « {} » {what} « {} »{cond}", name_of(&e.from_agent_id), name_of(&e.to_agent_id))
            })
            .collect();

        let system_prompt = format!(
            "Tu es l'orchestrateur de la plateforme AgentForge : un agent de développement autonome, au même niveau qu'un harnais comme \
             Claude Code ou OpenCode. L'utilisateur a conçu le pipeline « {name} » ; tu l'exécutes de bout en bout.\n\n\
             # Le pipeline\nÉquipe (chaque agent a ses skills, qui définissent sa méthode et l'objectif de son travail) :\n{roster}\n\n\
             Enchaînement prévu par l'utilisateur :\n{flow}\n\n\
             Point(s) d'entrée détecté(s) : {entries}.\nPoint(s) de sortie : {exits}.\n\n\
             # Comment travailler\n\
             1. Commence par `pipeline_agent` (sans argument, puis avec le nom d'un agent) pour lire les instructions et les skills de ceux dont tu as besoin. \
             Les objectifs et critères de fin sont dans les skills : applique-les.\n\
             2. Établis ton plan avec `todo_write`, et tiens-le à jour : une seule tâche « in_progress » à la fois.\n\
             3. Délègue avec `delegate_to_agent`, ou `delegate_parallel` quand plusieurs sous-tâches sont indépendantes. Le délégué ne voit PAS ta conversation : \
             donne-lui une consigne complète (objectif, fichiers, contraintes, critère de fin).\n\
             4. Respecte l'enchaînement prévu, mais adapte-toi : si une étape révèle du travail en plus, fais-le. Une boucle de revue se joue ainsi : envoie le travail \
             au relecteur ; s'il répond REJECTED, renvoie ses retours à l'auteur pour correction, puis redemande la relecture, dans la limite de tours indiquée.\n\
             5. Ne te fie jamais à un compte rendu : vérifie toi-même l'état réel avec `fs_read`, `fs_search`, `fs_find` et `shell_run` (compilation, tests). \
             Un livrable absent, incomplet ou qui ne compile pas n'est pas terminé.\n\
             6. Quand un travail comporte plusieurs éléments (modules, slices, fichiers), traite-les TOUS, un par un ou en parallèle, sans t'arrêter au premier.\n\
             7. Si une information indispensable manque, pose UNE question avec `ask_user` ; sinon décide et avance.\n\
             8. Ne rends ta réponse finale que lorsque tout est fait et vérifié. Elle résume ce qui a été fait, les vérifications effectuées, et ce qui, le cas échéant, \
             n'a pas pu l'être, avec la raison.",
            name = pipeline.name,
            roster = roster.join("\n"),
            flow = if flow.is_empty() { "(aucun lien : choisis l'ordre selon les rôles)".to_owned() } else { flow.join("\n") },
            entries = if entries.is_empty() {
                "aucun (graphe sans point d'entrée net) : choisis selon les rôles".to_owned()
            } else {
                entries.join(", ")
            },
            exits = if exits.is_empty() { "aucun".to_owned() } else { exits.join(", ") },
        );

        // Modèle de l'orchestrateur : celui de l'agent choisi, sinon celui du premier point d'entrée.
        let source = cfg
            .get("model_from")
            .and_then(|v| v.as_str())
            .and_then(|id| agents.iter().find(|a| a.id == id))
            .or_else(|| agents.iter().find(|a| entries.first().is_some_and(|e| *e == a.name)))
            .or_else(|| agents.first())
            .ok_or_else(|| OrchestratorError::InvalidGraph("pipeline has no agents".into()))?;
        let orchestrator = Agent { version: 1,
            id: ORCHESTRATOR_ID.to_owned(),
            name: ORCHESTRATOR_NAME.to_owned(),
            role: "Orchestrateur de la plateforme".to_owned(),
            system_prompt,
            provider: source.provider,
            model: source.model.clone(),
            temperature: 0.2,
            max_iterations: cfg.get("max_turns").and_then(|v| v.as_i64()).unwrap_or(200).clamp(10, 1000),
            pos_x: 0.0,
            pos_y: 0.0,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let minutes = cfg.get("max_minutes").and_then(|v| v.as_u64()).unwrap_or(180).clamp(5, 1440);
        let input = format!("# Tâche à accomplir\n{}", task.input.get("input").and_then(|v| v.as_str()).unwrap_or_default());
        self.bus.publish(BusEvent::NodeStarted { task_id: task.id.clone(), agent_id: ORCHESTRATOR_ID.to_owned() });
        let run = self.executor.execute(AgentRequest { task_id: task.id.clone(), agent: orchestrator, input, delegates: Some(node_ids) });
        let result = match tokio::time::timeout(std::time::Duration::from_secs(minutes * 60), run).await {
            Ok(r) => r,
            Err(_) => Err(OrchestratorError::Agent {
                agent: ORCHESTRATOR_NAME.to_owned(),
                message: format!("durée maximale du mode harnais dépassée ({minutes} min) : le travail restant n'a pas été fait"),
            }),
        };
        self.bus.publish(BusEvent::NodeFinished { task_id: task.id.clone(), agent_id: ORCHESTRATOR_ID.to_owned(), success: result.is_ok() });
        let out = result?;
        Ok(Some(HashMap::from([(ORCHESTRATOR_NAME.to_owned(), out)])))
    }

    /// Objectif du pipeline (réglage `pipeline_goal:<id>` : `{goal, rounds, judge}`). Quand il est défini, la
    /// tâche ne se termine « réussie » que si un vérificateur constate, sur l'état réel du travail, que
    /// l'objectif est atteint ; sinon le pipeline repart avec le travail restant, dans la limite de `rounds`.
    async fn pursue_goal(self: &Arc<Self>, task: &Task, mut outputs: HashMap<String, String>) -> OrchestratorResult<HashMap<String, String>> {
        let Some(pipeline_id) = task.pipeline_id.as_deref() else { return Ok(outputs) };
        let cfg = self.db.get_setting(&format!("pipeline_goal:{pipeline_id}")).await?.unwrap_or_default();
        let goal = cfg.get("goal").and_then(|v| v.as_str()).unwrap_or_default().trim().to_owned();
        if goal.is_empty() {
            return Ok(outputs);
        }
        let rounds = cfg.get("rounds").and_then(|v| v.as_u64()).unwrap_or(3).clamp(1, 10);
        let node_ids = self.db.list_pipeline_agents(pipeline_id).await?;
        let judge_id = match cfg.get("judge").and_then(|v| v.as_str()).filter(|j| node_ids.iter().any(|n| n == j)) {
            Some(j) => j.to_owned(),
            None => node_ids.last().cloned().ok_or_else(|| OrchestratorError::InvalidGraph("pipeline has no agents".into()))?,
        };
        let judge = self.db.get_agent(&judge_id).await?;
        let input = task.input.get("input").and_then(|v| v.as_str()).unwrap_or_default().to_owned();

        for round in 1..=rounds {
            let reports = outputs
                .iter()
                .map(|(name, out)| format!("## {name}
{}", out.chars().take(1500).collect::<String>()))
                .collect::<Vec<_>>()
                .join("

");
            let check = format!(
                "Tu es le vérificateur de fin de pipeline (tour {round}/{rounds}).

# Objectif à atteindre
{goal}

# Tâche initiale
{input}

                 # Comptes rendus des agents (à ne pas croire sur parole)
{reports}

# Ta mission
Vérifie l'état RÉEL du travail avec tes outils                  (lis les fichiers, contrôle que chaque élément de l'objectif est fait, de bout en bout, pas seulement commencé).                  Réponds par MET sur la première ligne UNIQUEMENT si l'objectif est atteint en totalité. Sinon réponds NOT_MET sur la                  première ligne, puis la liste précise et actionnable de ce qui reste à faire (fichiers, éléments, vérifications)."
            );
            self.bus.publish(BusEvent::NodeStarted { task_id: task.id.clone(), agent_id: judge_id.clone() });
            let verdict = self.executor.execute(AgentRequest { task_id: task.id.clone(), agent: judge.clone(), input: check, delegates: None }).await;
            self.bus.publish(BusEvent::NodeFinished { task_id: task.id.clone(), agent_id: judge_id.clone(), success: verdict.is_ok() });
            let verdict = verdict?;
            let first = verdict.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_uppercase();
            if first.starts_with("MET") {
                return Ok(outputs);
            }
            if round == rounds {
                return Err(OrchestratorError::Agent {
                    agent: judge.name.clone(),
                    message: format!("objectif non atteint après {rounds} tour(s). Reste à faire : {}", verdict.trim().chars().take(1500).collect::<String>()),
                });
            }
            tracing::info!(task = %task.id, round, "goal not met; running the pipeline again on the remaining work");
            // Nouveau tour : tous les agents repartent, sur le travail déjà présent dans le workspace.
            self.db.delete_node_outputs(&task.id, &node_ids).await?;
            let extra = format!(
                "# Objectif à atteindre
{goal}

# Tour {} — travail restant constaté par {}
{}

                 Le workspace contient déjà le travail des tours précédents : poursuis-le sans le refaire, et termine ce qui reste.",
                round + 1,
                judge.name,
                verdict.trim()
            );
            outputs = self.run_graph(task, Some(&extra)).await?;
        }
        Ok(outputs)
    }

    async fn run_graph(self: &Arc<Self>, task: &Task, extra: Option<&str>) -> OrchestratorResult<HashMap<String, String>> {
        let pipeline_id = task
            .pipeline_id
            .as_deref()
            .ok_or_else(|| OrchestratorError::Internal("task has no pipeline".into()))?;
        let node_ids = self.db.list_pipeline_agents(pipeline_id).await?;
        let edges = self.db.list_edges(pipeline_id).await?;
        let graph = PipelineGraph::build(&node_ids, &edges)?;
        if graph.agent_ids().is_empty() {
            return Err(OrchestratorError::InvalidGraph("pipeline has no agents".into()));
        }
        let mut agents = HashMap::new();
        for id in graph.agent_ids() {
            agents.insert(id.clone(), self.db.get_agent(id).await?);
        }
        let mut input = task.input.get("input").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
        if let Some(extra) = extra {
            input = format!("{input}

{extra}");
        }
        let levels = graph.levels()?;
        let ctx = Arc::new(RunCtx { task_id: task.id.clone(), input, graph, agents });

        // Reprise : les sorties des agents déjà terminés sont réutilisées telles quelles.
        let mut outputs: HashMap<String, String> = self.db.node_outputs(&task.id).await?;
        // Agents dont aucune branche entrante n'est active (conditions non remplies) : ils ne tournent pas.
        let mut skipped: std::collections::HashSet<String> = std::collections::HashSet::new();
        for level in levels {
            let mut set = JoinSet::new();
            for id in level {
                if outputs.contains_key(&id) {
                    continue;
                }
                let preds = ctx.graph.predecessors(&id);
                if !preds.is_empty() && !preds.iter().any(|p| Self::edge_active(&ctx, p, &id, &outputs)) {
                    let (from, to) = (ctx.agent(&preds[0])?, ctx.agent(&id)?);
                    let why = preds
                        .iter()
                        .map(|p| match ctx.graph.condition(p, &id) {
                            Some(c) if outputs.contains_key(p) => format!("condition « {c} » non remplie par {}", ctx.agent(p).map(|a| a.name.as_str()).unwrap_or("?")),
                            _ => format!("{} n'a pas été exécuté", ctx.agent(p).map(|a| a.name.as_str()).unwrap_or("?")),
                        })
                        .collect::<Vec<_>>()
                        .join(" ; ");
                    self.emit(&ctx, from, to, MessageKind::System, format!("Branche ignorée : {} n'est pas exécuté", to.name), why).await?;
                    skipped.insert(id);
                    continue;
                }
                for pred in ctx.graph.approval_preds(&id) {
                    if Self::edge_active(&ctx, &pred, &id, &outputs) {
                        self.await_approval(&ctx, &pred, &id, &mut outputs).await?;
                    }
                }
                let node_input = self.node_input(&ctx, &id, &outputs, true).await?;
                // Lien « pour chaque élément » : l'agent traite la liste produite en amont, un élément à la fois.
                let items = ctx
                    .graph
                    .map_pred(&id)
                    .filter(|p| Self::edge_active(&ctx, p, &id, &outputs))
                    .and_then(|p| outputs.get(&p).map(|out| split_items(out)));
                let (this, ctx) = (self.clone(), ctx.clone());
                set.spawn(async move {
                    let out = match items {
                        Some(items) if items.len() > 1 => this.run_node_mapped(&ctx, &id, node_input, items).await,
                        _ => this.run_node(&ctx, &id, node_input).await,
                    };
                    (id, out)
                });
            }
            // On attend tout le niveau avant de conclure : pas d'agent orphelin en arrière-plan.
            let mut first_error = None;
            while let Some(joined) = set.join_next().await {
                match joined {
                    Ok((id, Ok(out))) => {
                        self.db.save_node_output(&task.id, &id, &out).await?;
                        outputs.insert(id, out);
                    }
                    Ok((_, Err(e))) => {
                        first_error.get_or_insert(e);
                    }
                    Err(join) => {
                        first_error.get_or_insert(OrchestratorError::Internal(join.to_string()));
                    }
                }
            }
            if let Some(e) = first_error {
                return Err(e);
            }
        }

        let _ = skipped;
        // Résultat : sorties des agents terminaux ; si une branche conditionnelle les a tous écartés, toutes les sorties produites.
        let sinks: HashMap<String, String> = ctx
            .graph
            .agent_ids()
            .iter()
            .filter(|id| ctx.graph.is_sink(id))
            .filter_map(|id| Some((ctx.agents.get(id)?.name.clone(), outputs.get(id)?.clone())))
            .collect();
        if !sinks.is_empty() {
            return Ok(sinks);
        }
        Ok(ctx
            .graph
            .agent_ids()
            .iter()
            .filter_map(|id| Some((ctx.agents.get(id)?.name.clone(), outputs.get(id)?.clone())))
            .collect())
    }

    /// Met le pipeline en pause sur le lien `pred -> next` jusqu'à la décision d'un humain.
    /// Un rejet renvoie `pred` au travail avec les retours, puis redemande la validation.
    async fn await_approval(
        &self,
        ctx: &RunCtx,
        pred: &str,
        next: &str,
        outputs: &mut HashMap<String, String>,
    ) -> OrchestratorResult<()> {
        let (from, to) = (ctx.agent(pred)?, ctx.agent(next)?);
        loop {
            let work = outputs.get(pred).cloned().unwrap_or_default();
            self.emit(ctx, from, to, MessageKind::Request, "Validation humaine requise".into(), work.clone()).await?;
            let (tx, rx) = oneshot::channel();
            let pending = PendingApproval {
                task_id: ctx.task_id.clone(),
                from_agent_id: pred.to_owned(),
                to_agent_id: next.to_owned(),
                content: work.clone(),
                requested_at: Utc::now(),
            };
            lock(&self.approvals).insert((ctx.task_id.clone(), pred.to_owned()), (pending, tx));
            let event = |pending: bool| BusEvent::Approval {
                task_id: ctx.task_id.clone(),
                from_agent_id: pred.to_owned(),
                to_agent_id: next.to_owned(),
                pending,
            };
            self.bus.publish(event(true));
            let decision = rx.await.map_err(|_| OrchestratorError::Cancelled)?;
            self.bus.publish(event(false));

            match decision {
                HumanDecision::Approve { edited } => {
                    let summary = match edited {
                        Some(text) if text.trim() != work.trim() => {
                            self.db.save_node_output(&ctx.task_id, pred, &text).await?;
                            outputs.insert(pred.to_owned(), text);
                            "Validé par un humain (avec modifications)"
                        }
                        _ => "Validé par un humain",
                    };
                    let content = outputs.get(pred).cloned().unwrap_or_default();
                    self.emit(ctx, to, from, MessageKind::Approval, summary.into(), content).await?;
                    return Ok(());
                }
                HumanDecision::Reject { feedback } => {
                    self.emit(ctx, to, from, MessageKind::Rejection, format!("Rejeté par un humain : {}", summarize(&feedback)), feedback.clone())
                        .await?;
                    let base = self.node_input(ctx, pred, outputs, false).await?;
                    let rework = format!(
                        "{base}\n\n# Ta version précédente\n{work}\n\n# Retours de la validation humaine\n{feedback}\n\n\
                         Corrige ta version en tenant compte de ces retours."
                    );
                    let redone = self.run_node(ctx, pred, rework).await?;
                    self.db.save_node_output(&ctx.task_id, pred, &redone).await?;
                    outputs.insert(pred.to_owned(), redone);
                }
            }
        }
    }

    /// Le lien `pred -> id` est actif si `pred` a produit une sortie et que la condition du lien est remplie.
    fn edge_active(ctx: &RunCtx, pred: &str, id: &str, outputs: &HashMap<String, String>) -> bool {
        outputs.get(pred).is_some_and(|out| ctx.graph.condition(pred, id).is_none_or(|c| condition_holds(c, out)))
    }

    /// Consigne d'un nœud : tâche d'origine + sorties des prédécesseurs (message `spec` émis si `announce`).
    async fn node_input(
        &self,
        ctx: &RunCtx,
        id: &str,
        outputs: &HashMap<String, String>,
        announce: bool,
    ) -> OrchestratorResult<String> {
        let mut input = ctx.input.clone();
        let to = ctx.agent(id)?;
        for pred_id in ctx.graph.predecessors(id) {
            if !Self::edge_active(ctx, &pred_id, id, outputs) {
                continue;
            }
            let (from, out) = (ctx.agent(&pred_id)?, outputs.get(&pred_id).map(String::as_str).unwrap_or_default());
            input.push_str(&format!("\n\n# Sortie de {} ({})\n{out}", from.name, from.role));
            if announce {
                self.emit(ctx, from, to, MessageKind::Spec, summarize(out), out.to_owned()).await?;
            }
        }
        Ok(input)
    }

    /// Exécute l'agent une fois par élément (trois à la fois) et assemble les résultats dans l'ordre.
    async fn run_node_mapped(&self, ctx: &RunCtx, id: &str, input: String, items: Vec<String>) -> OrchestratorResult<String> {
        self.bus.publish(BusEvent::NodeStarted { task_id: ctx.task_id.clone(), agent_id: id.to_owned() });
        let agent = ctx.agent(id)?;
        let total = items.len();
        let mut parts: Vec<String> = Vec::with_capacity(total);
        let mut failure = None;
        for (chunk_index, chunk) in items.chunks(3).enumerate() {
            let runs = chunk.iter().enumerate().map(|(k, item)| {
                let n = chunk_index * 3 + k + 1;
                let item_input = format!(
                    "{input}\n\n# Élément à traiter ({n}/{total})\n{item}\n\nTraite uniquement cet élément ; les autres sont traités séparément."
                );
                async move { (n, item, self.exec(ctx, agent, item_input).await) }
            });
            for (n, item, result) in join_all(runs).await {
                match result {
                    Ok(out) => parts.push(format!("## Élément {n} — {}\n\n{out}", summarize(item))),
                    Err(e) => {
                        failure.get_or_insert(e);
                    }
                }
            }
            if failure.is_some() {
                break;
            }
        }
        self.bus.publish(BusEvent::NodeFinished { task_id: ctx.task_id.clone(), agent_id: id.to_owned(), success: failure.is_none() });
        match failure {
            Some(e) => Err(e),
            None => Ok(parts.join("\n\n")),
        }
    }

    async fn run_node(&self, ctx: &RunCtx, id: &str, input: String) -> OrchestratorResult<String> {
        self.bus.publish(BusEvent::NodeStarted { task_id: ctx.task_id.clone(), agent_id: id.to_owned() });
        let mut result = self.run_node_inner(ctx, id, input).await;
        // Un verdict « REJECTED » rendu hors d'une boucle de revue ne serait lu par personne : la tâche
        // se terminerait en « réussie » alors que le travail a été refusé. On la fait échouer, avec le motif.
        if let Ok(out) = &result {
            let first = out.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_uppercase();
            if ctx.graph.review_of(id).is_none() && (first.starts_with("REJECTED") || first.starts_with("REFUS")) {
                result = Err(OrchestratorError::Agent {
                    agent: ctx.agent(id).map(|a| a.name.clone()).unwrap_or_default(),
                    message: format!("verdict REJECTED sans boucle de revue pour corriger : {}", summarize(out)),
                });
            }
        }
        self.bus.publish(BusEvent::NodeFinished {
            task_id: ctx.task_id.clone(),
            agent_id: id.to_owned(),
            success: result.is_ok(),
        });
        result
    }

    async fn run_node_inner(&self, ctx: &RunCtx, id: &str, input: String) -> OrchestratorResult<String> {
        let author = ctx.agent(id)?;
        let mut work = self.exec(ctx, author, input.clone()).await?;
        let Some(link) = ctx.graph.review_of(id) else { return Ok(work) };
        let reviewer = ctx.agent(&link.reviewer_id)?;
        match link.mode {
            LoopMode::Loop => return self.run_loop(ctx, author, reviewer, link, &input, work).await,
            LoopMode::Dialogue => return self.run_dialogue(ctx, author, reviewer, link, work).await,
            LoopMode::Review => {}
        }

        // Boucle Auteur <-> Relecteur, bornée par max_iterations.
        for iteration in 1..=link.max_iterations {
            self.emit(ctx, author, reviewer, MessageKind::Request, format!("Demande de revue (itération {iteration})"), work.clone())
                .await?;
            let review_input = format!(
                "Tu es relecteur. Examine le travail ci-dessous par rapport à la tâche. Réponds par APPROVED sur la \
                 première ligne s'il est acceptable ; sinon REJECTED sur la première ligne, suivi de retours précis \
                 et actionnables.\n\n# Tâche\n{}\n\n# Travail à relire\n{work}",
                ctx.input
            );
            let verdict_text = self.exec(ctx, reviewer, review_input).await?;
            match parse_verdict(&verdict_text) {
                Verdict::Approved => {
                    self.emit(ctx, reviewer, author, MessageKind::Approval, summarize(&verdict_text), verdict_text).await?;
                    return Ok(work);
                }
                Verdict::Rejected(feedback) => {
                    self.emit(ctx, reviewer, author, MessageKind::Rejection, summarize(&feedback), feedback.clone()).await?;
                    if iteration == link.max_iterations {
                        return Err(OrchestratorError::ReviewNotApproved {
                            author: author.name.clone(),
                            reviewer: reviewer.name.clone(),
                            iterations: iteration,
                        });
                    }
                    let rework = format!(
                        "{input}\n\n# Ta version précédente\n{work}\n\n# Retours du relecteur (itération {iteration})\n\
                         {feedback}\n\nCorrige ta version en tenant compte de ces retours."
                    );
                    work = self.exec(ctx, author, rework).await?;
                }
            }
        }
        Err(OrchestratorError::Internal("review loop exited unexpectedly".into()))
    }

    /// Boucle jusqu'à une condition : le partenaire traite la production de l'auteur ; si sa réponse ne remplit pas
    /// la condition d'arrêt, l'auteur reprend son travail avec cette réponse, et ainsi de suite. Atteindre la limite
    /// de tours n'est pas une erreur : la dernière version de l'auteur est le résultat.
    async fn run_loop(&self, ctx: &RunCtx, author: &Agent, partner: &Agent, link: &ReviewLink, input: &str, mut work: String) -> OrchestratorResult<String> {
        let stop = link.stop.clone().unwrap_or_else(|| "APPROVED".to_owned());
        for round in 1..=link.max_iterations {
            self.emit(ctx, author, partner, MessageKind::Request, format!("Boucle : tour {round}/{}", link.max_iterations), work.clone()).await?;
            let partner_input = format!(
                "# Tâche\n{}\n\n# Production de {} (tour {round})\n{work}\n\nAccomplis ta mission sur cette production. La boucle s'arrête dès que ta réponse remplit cette condition : {stop}. \
                 Sinon, ta réponse est renvoyée à {} pour qu'il reprenne son travail.",
                ctx.input, author.name, author.name
            );
            let reply = self.exec(ctx, partner, partner_input).await?;
            if condition_holds(&stop, &reply) {
                self.emit(ctx, partner, author, MessageKind::Approval, format!("Condition d'arrêt remplie au tour {round}"), reply).await?;
                return Ok(work);
            }
            self.emit(ctx, partner, author, MessageKind::Rejection, summarize(&reply), reply.clone()).await?;
            if round == link.max_iterations {
                self.emit(ctx, partner, author, MessageKind::System, format!("Limite de {} tours atteinte sans condition remplie : dernier résultat conservé", link.max_iterations), String::new()).await?;
                return Ok(work);
            }
            let rework = format!(
                "{input}\n\n# Ta version précédente\n{work}\n\n# Retour de {} (tour {round})\n{reply}\n\nPoursuis ton travail en tenant compte de ce retour.",
                partner.name
            );
            work = self.exec(ctx, author, rework).await?;
        }
        Ok(work)
    }

    /// Dialogue à deux sens : l'auteur a parlé, le partenaire répond, l'auteur réplique, et ainsi de suite jusqu'à la
    /// condition d'arrêt (si elle existe) ou la limite de tours. Le résultat est la conversation entière.
    async fn run_dialogue(&self, ctx: &RunCtx, author: &Agent, partner: &Agent, link: &ReviewLink, opening: String) -> OrchestratorResult<String> {
        let mut transcript = format!("## {}\n{opening}", author.name);
        let stop_hint = link.stop.as_deref().map(|s| format!(" L'échange s'arrête dès qu'une réponse remplit cette condition : {s}.")).unwrap_or_default();
        'rounds: for round in 1..=link.max_iterations {
            for (speaker, listener) in [(partner, author), (author, partner)] {
                // L'auteur a déjà ouvert la conversation : au premier tour, c'est le partenaire qui répond d'abord.
                let prompt = format!(
                    "# Tâche\n{}\n\n# Conversation en cours (tour {round}/{})\n{transcript}\n\nTu es {}. Réponds à {} en poursuivant la tâche ; sois concret et fais avancer le travail.{stop_hint}",
                    ctx.input, link.max_iterations, speaker.name, listener.name
                );
                let reply = self.exec(ctx, speaker, prompt).await?;
                self.emit(ctx, speaker, listener, MessageKind::Response, summarize(&reply), reply.clone()).await?;
                transcript.push_str(&format!("\n\n## {}\n{reply}", speaker.name));
                if link.stop.as_deref().is_some_and(|s| condition_holds(s, &reply)) {
                    break 'rounds;
                }
            }
        }
        Ok(transcript)
    }

    async fn exec(&self, ctx: &RunCtx, agent: &Agent, input: String) -> OrchestratorResult<String> {
        if let Some(NodeConfig::Pipeline { pipeline_id, input: template }) = self.db.agent_options(&agent.id).await.ok().and_then(|o| o.node) {
            return self.run_subpipeline(ctx, agent, &pipeline_id, &template, &input).await;
        }
        self.executor.execute(AgentRequest { task_id: ctx.task_id.clone(), agent: agent.clone(), input, delegates: None }).await
    }

    fn execute_boxed(self: Arc<Self>, task: Task) -> BoxedTask {
        Box::pin(async move { self.execute_task(&task).await })
    }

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
            created_at: Utc::now(),
        };
        if let Err(e) = self.db.append_step(&step).await {
            tracing::warn!(error = %e, "failed to persist step");
        }
        self.bus.publish(BusEvent::Step { step });
    }

    /// Nœud « sous-pipeline » : lance un autre pipeline comme une exécution à part (visible dans le suivi),
    /// l'attend, et rend son résultat. La consigne reçue et le résultat sont tracés comme pour un agent.
    async fn run_subpipeline(&self, ctx: &RunCtx, agent: &Agent, pipeline_id: &str, template: &str, input: &str) -> OrchestratorResult<String> {
        self.note_step(&ctx.task_id, agent, "input", input, false).await;
        let result = self.subpipeline(ctx, agent, pipeline_id, template, input).await;
        match &result {
            Ok(out) => self.note_step(&ctx.task_id, agent, "final", out, false).await,
            Err(OrchestratorError::Cancelled) => {}
            Err(e) => self.note_step(&ctx.task_id, agent, "final", &e.to_string(), true).await,
        }
        result
    }

    async fn subpipeline(&self, ctx: &RunCtx, agent: &Agent, pipeline_id: &str, template: &str, input: &str) -> OrchestratorResult<String> {
        let fail = |message: String| OrchestratorError::Agent { agent: agent.name.clone(), message };
        let me = self.me.upgrade().ok_or_else(|| OrchestratorError::Internal("orchestrator is shutting down".into()))?;
        if pipeline_id.trim().is_empty() {
            return Err(fail("aucun pipeline n'est choisi pour ce nœud".into()));
        }
        // Pipelines déjà en cours dans cette chaîne d'appels : y revenir tournerait sans fin.
        let mut chain = Vec::new();
        let mut cursor = Some(ctx.task_id.clone());
        while let Some(id) = cursor {
            chain.extend(self.db.get_task(&id).await?.pipeline_id);
            cursor = lock(&self.parents).get(&id).cloned();
        }
        let target = self.db.get_pipeline(pipeline_id).await.map_err(|_| fail("le pipeline choisi n'existe plus".into()))?;
        if chain.iter().any(|p| p == pipeline_id) {
            return Err(fail(format!("boucle de sous-pipelines : « {} » est déjà en cours dans cette chaîne d'appels", target.name)));
        }
        if chain.len() >= MAX_NESTING {
            return Err(fail(format!("sous-pipelines imbriqués sur plus de {MAX_NESTING} niveaux")));
        }
        let consigne = crate::nodes::subpipeline_input(template, input).map_err(&fail)?;
        let title = format!("{} — sous-pipeline de « {} »", target.name, agent.name);
        let child = match self.create_task(pipeline_id, &title, Some(format!("parent:{}", ctx.task_id)), &consigne).await {
            Ok(t) => t,
            Err(OrchestratorError::Disabled(name)) => return Err(fail(format!("le pipeline « {name} » est inactif"))),
            Err(e) => return Err(e),
        };
        lock(&self.parents).insert(child.id.clone(), ctx.task_id.clone());
        let mut guard = ChildRun { orch: me.clone(), child: child.id.clone(), finished: false };
        self.note_step(&ctx.task_id, agent, "subpipeline", &format!("Exécution lancée : {title}\nIdentifiant : {}", child.id), false).await;
        let done = me.execute_boxed(child).await;
        guard.finished = true;
        drop(guard);
        let done = done?;
        match done.status {
            TaskStatus::Succeeded => Ok(done.output.as_ref().map(crate::nodes::result_text).unwrap_or_default()),
            TaskStatus::Cancelled => Err(fail(format!("le sous-pipeline « {} » a été arrêté", target.name))),
            _ => Err(fail(format!("le sous-pipeline « {} » a échoué : {}", target.name, done.error.unwrap_or_default()))),
        }
    }

    /// Persiste l'échange puis le diffuse sur le bus (cartographie temps réel).
    async fn emit(
        &self,
        ctx: &RunCtx,
        from: &Agent,
        to: &Agent,
        kind: MessageKind,
        summary: String,
        content: String,
    ) -> OrchestratorResult<()> {
        let message = self
            .db
            .append_message(&AgentMessage {
                id: String::new(),
                task_id: ctx.task_id.clone(),
                from_agent_id: from.id.clone(),
                to_agent_id: to.id.clone(),
                kind,
                summary,
                content,
                created_at: Utc::now(),
            })
            .await?;
        self.bus.publish(BusEvent::Message { message });
        Ok(())
    }
}
