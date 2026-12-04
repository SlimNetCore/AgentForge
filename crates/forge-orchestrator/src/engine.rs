//! Moteur d'exécution d'un pipeline : niveaux parallèles, boucles de revue bornées,
//! validation humaine, annulation et reprise (les agents déjà terminés ne sont pas rejoués).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use forge_core::models::{Agent, AgentMessage, MessageKind, Task, TaskStatus};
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
use crate::graph::{condition_holds, split_items, PipelineGraph};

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
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // Un verrou empoisonné ne protège que des tables simples : on continue avec leur contenu.
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Orchestrator {
    pub fn new(db: Db, executor: Arc<dyn AgentExecutor>, bus: MessageBus, max_concurrent_pipelines: usize) -> Arc<Self> {
        Arc::new(Self {
            db,
            executor,
            bus,
            permits: Arc::new(Semaphore::new(max_concurrent_pipelines.max(1))),
            runs: Mutex::new(HashMap::new()),
            approvals: Mutex::new(HashMap::new()),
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
        Ok(self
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
            .await?)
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
                agent_id: (!agent.id.is_empty()).then(|| agent.id.clone()),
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
            let out = self.executor.execute(AgentRequest { task_id: task.id.clone(), agent, input }).await;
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
            let _permit = self.permits.acquire().await.map_err(|e| OrchestratorError::Internal(e.to_string()))?;
            self.db.finish_task(&task.id, TaskStatus::Running, None, None).await?;
            self.run_graph(task).await
        };
        // L'annulation abandonne le futur d'exécution : les agents en cours (JoinSet) sont interrompus.
        let result = tokio::select! {
            r = run => r,
            () = control.wait() => Err(OrchestratorError::Cancelled),
        };
        lock(&self.runs).remove(&task.id);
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

    async fn run_graph(self: &Arc<Self>, task: &Task) -> OrchestratorResult<HashMap<String, String>> {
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
        let input = task.input.get("input").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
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
        let result = self.run_node_inner(ctx, id, input).await;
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

    async fn exec(&self, ctx: &RunCtx, agent: &Agent, input: String) -> OrchestratorResult<String> {
        self.executor.execute(AgentRequest { task_id: ctx.task_id.clone(), agent: agent.clone(), input }).await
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
