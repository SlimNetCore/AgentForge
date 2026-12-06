//! Restriction d'un pipeline à certains membres : un pipeline restreint est introuvable pour les autres
//! (liste, détail, exécutions, événements, mémoire, fil d'activité). Les administrateurs, la clé d'API et
//! l'application locale voient tout.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use forge_db::access::{PipelineChild, Subject};
use forge_orchestrator::events::BusEvent;
use serde_json::Value;

use crate::commands::caller::{Caller, Role};
use crate::commands::error::{CommandError, CommandResult};
use crate::Runtime;

/// Qui ne voit que ce qu'on lui ouvre : un membre non administrateur sur un espace d'équipe.
fn restricted(caller: &Caller) -> Option<&str> {
    if caller.team && caller.role != Role::Admin { caller.user_id.as_deref() } else { None }
}

/// Les pipelines que ce membre ne voit pas (vide si rien n'est restreint pour lui).
pub async fn hidden(rt: &Runtime, caller: &Caller) -> CommandResult<HashSet<String>> {
    let mut out = HashSet::new();
    let Some(user) = restricted(caller) else { return Ok(out) };
    for pipeline in rt.db.restricted_pipelines().await? {
        if !rt.db.pipeline_visible_to(&pipeline, user).await? {
            out.insert(pipeline);
        }
    }
    Ok(out)
}

/// Le membre peut-il voir ce pipeline ?
pub async fn can_see_pipeline(rt: &Runtime, caller: &Caller, pipeline_id: &str) -> CommandResult<bool> {
    Ok(!hidden(rt, caller).await?.contains(pipeline_id))
}

/// Le membre peut-il voir cette exécution (celle de son pipeline) ?
pub async fn can_see_task(rt: &Runtime, caller: &Caller, task_id: &str) -> CommandResult<bool> {
    let hidden = hidden(rt, caller).await?;
    if hidden.is_empty() {
        return Ok(true);
    }
    Ok(rt.db.pipeline_of(PipelineChild::Task, task_id).await?.is_none_or(|p| !hidden.contains(&p)))
}

/// Même erreur que pour un objet qui n'existe pas : rien ne révèle qu'il existe.
fn gone(entity: &'static str, id: &str) -> CommandError {
    CommandError::Db(forge_db::DbError::NotFound { entity, id: id.to_owned() })
}

fn text<'a>(v: &'a Value, pointer: &str) -> Option<&'a str> {
    v.pointer(pointer).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// Refuse (« introuvable ») une commande qui vise un pipeline, ou l'exécution d'un pipeline, que le membre ne voit pas.
pub async fn guard(rt: &Runtime, caller: &Caller, cmd: &str, args: &Value) -> CommandResult<()> {
    let hidden = hidden(rt, caller).await?;
    if hidden.is_empty() {
        return Ok(());
    }
    let check = |pipeline: &str| if hidden.contains(pipeline) { Err(gone("pipeline", pipeline)) } else { Ok(()) };
    for p in ["/pipelineId", "/pipeline/id"] {
        if let Some(id) = text(args, p) {
            check(id)?;
        }
    }
    for id in args.get("pipelineIds").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        check(id)?;
    }
    // L'Assistant lit et modifie tous les pipelines sans connaître l'appelant : tant que des pipelines sont
    // réservés à d'autres, il n'est pas ouvert à ce membre (aucun nom, aucun contenu ne peut en sortir).
    let assistant = cmd == "assistant_send" || (cmd == "agent_test" && text(args, "/agent/id") == Some(forge_orchestrator::builder_tools::ASSISTANT_ID));
    if assistant {
        return Err(CommandError::Forbidden("l'Assistant est indisponible pour vous tant que des pipelines sont réservés à d'autres membres : demandez à un administrateur".into()));
    }
    // Réglages rattachés à un pipeline (« pipeline_params:<id> », « guardrails:<id> »…).
    if matches!(cmd, "settings_get" | "settings_set") && let Some(key) = text(args, "/key") {
        for part in key.split(':').skip(1) {
            check(part)?;
        }
    }
    // Un fichier de l'espace de travail lu par son chemin (« runs/<exécution>/… ») sans passer par l'exécution.
    if cmd == "workspace_file" && let Some(path) = text(args, "/path") {
        let normalized = path.replace('\\', "/");
        let mut parts = normalized.split('/').filter(|s| !s.is_empty() && *s != ".");
        if parts.next() == Some("runs") && let Some(task) = parts.next() {
            child(rt, &hidden, PipelineChild::Task, task).await?;
        }
    }
    let id = text(args, "/id");
    match (cmd, id) {
        ("pipeline_detail" | "pipeline_delete" | "pipeline_exclusive_agents" | "pipeline_delete_full", Some(id)) => check(id)?,
        ("versions_list", _) if text(args, "/entityType") == Some("pipeline") => {
            if let Some(id) = text(args, "/entityId") {
                check(id)?;
            }
        }
        ("edge_delete", Some(id)) => child(rt, &hidden, PipelineChild::Edge, id).await?,
        ("pipeline_memory_update" | "pipeline_memory_delete", Some(id)) => child(rt, &hidden, PipelineChild::Memory, id).await?,
        ("version_restore" | "version_rename", Some(id)) => child(rt, &hidden, PipelineChild::Version, id).await?,
        ("human_answer", Some(id)) => {
            if let Some(task) = rt.human.pending().into_iter().find(|r| r.id == id).map(|r| r.task_id) {
                child(rt, &hidden, PipelineChild::Task, &task).await?;
            }
        }
        _ => {}
    }
    if let Some(task) = text(args, "/taskId") {
        child(rt, &hidden, PipelineChild::Task, task).await?;
    }
    Ok(())
}

async fn child(rt: &Runtime, hidden: &HashSet<String>, kind: PipelineChild, id: &str) -> CommandResult<()> {
    match rt.db.pipeline_of(kind, id).await? {
        Some(pipeline) if hidden.contains(&pipeline) => Err(gone(if matches!(kind, PipelineChild::Task) { "task" } else { "pipeline" }, id)),
        _ => Ok(()),
    }
}

/// Retire d'une liste ce qui appartient à un pipeline que le membre ne voit pas.
const FILTERED: &[&str] = &["pipeline_list", "task_list", "approvals_pending", "human_pending", "decisions_recent", "audit_list", "pipeline_usage"];

pub async fn filter_result(rt: &Runtime, caller: &Caller, cmd: &str, result: &mut Value) -> CommandResult<()> {
    if !FILTERED.contains(&cmd) && cmd != "workspace_usage" {
        return Ok(());
    }
    let hidden = hidden(rt, caller).await?;
    if hidden.is_empty() {
        return Ok(());
    }
    // Inventaire des fichiers : un objet dont la liste `runs` est triée comme les autres.
    if cmd == "workspace_usage" {
        let Some(runs) = result.get_mut("runs").and_then(Value::as_array_mut) else { return Ok(()) };
        let mut keep = Vec::with_capacity(runs.len());
        for run in runs.iter() {
            let hides = match text(run, "/task_id") {
                Some(task) => rt.db.pipeline_of(PipelineChild::Task, task).await?.is_some_and(|p| hidden.contains(&p)),
                None => false,
            };
            keep.push(!hides);
        }
        let mut keep = keep.into_iter();
        runs.retain(|_| keep.next().unwrap_or(true));
        let total: u64 = runs.iter().filter_map(|r| r.get("bytes").and_then(Value::as_u64)).sum();
        result["total_bytes"] = Value::from(total);
        return Ok(());
    }
    let Some(items) = result.as_array_mut() else { return Ok(()) };
    let mut keep = Vec::with_capacity(items.len());
    let mut tasks: HashMap<String, bool> = HashMap::new();
    for item in items.iter() {
        let mut ok = !["/pipeline_id", "/pipelineId"].iter().any(|p| text(item, p).is_some_and(|id| hidden.contains(id)));
        if ok && cmd == "pipeline_list" {
            ok = !text(item, "/id").is_some_and(|id| hidden.contains(id));
        }
        if ok && let Some(task) = text(item, "/task_id").or_else(|| text(item, "/taskId")) {
            if !tasks.contains_key(task) {
                let hides = rt.db.pipeline_of(PipelineChild::Task, task).await?.is_some_and(|p| hidden.contains(&p));
                tasks.insert(task.to_owned(), hides);
            }
            ok = !tasks[task];
        }
        keep.push(ok);
    }
    let mut keep = keep.into_iter();
    items.retain(|_| keep.next().unwrap_or(true));
    Ok(())
}

/// Le fil d'activité d'un membre : sans les lignes d'un pipeline qu'il ne voit pas. On lit des pages brutes
/// jusqu'à en avoir assez de visibles, pour que « Charger plus » reste juste.
pub async fn activity_page(rt: &Runtime, caller: &Caller, limit: Option<i64>, before: Option<String>) -> CommandResult<Vec<forge_db::activity::ActivityEntry>> {
    let hidden = hidden(rt, caller).await?;
    let limit = limit.unwrap_or(100).clamp(1, 500);
    if hidden.is_empty() {
        return Ok(rt.db.activity_list(limit, before.as_deref()).await?);
    }
    let (mut out, mut cursor) = (Vec::new(), before);
    for _ in 0..20 {
        let page = rt.db.activity_list(limit, cursor.as_deref()).await?;
        let Some(last) = page.last().map(|e| e.id.clone()) else { break };
        let full = i64::try_from(page.len()).is_ok_and(|n| n == limit);
        out.extend(page.into_iter().filter(|e| !e.pipeline_id.as_ref().is_some_and(|p| hidden.contains(p))));
        cursor = Some(last);
        if i64::try_from(out.len()).is_ok_and(|n| n >= limit) || !full {
            break;
        }
    }
    out.truncate(usize::try_from(limit).unwrap_or(100));
    Ok(out)
}

/// Suit ce qu'un membre connecté peut voir, pour trier les événements du direct. Le résultat est recalculé
/// régulièrement : un accès retiré ou donné prend effet en quelques secondes, sans reconnexion.
pub struct Viewer {
    caller: Caller,
    hidden: HashSet<String>,
    refreshed: Option<Instant>,
    tasks: HashMap<String, Option<String>>,
}

const REFRESH: Duration = Duration::from_secs(5);

impl Viewer {
    pub fn new(caller: &Caller) -> Self {
        Self { caller: caller.clone(), hidden: HashSet::new(), refreshed: None, tasks: HashMap::new() }
    }

    async fn pipeline_of_task(&mut self, rt: &Runtime, task: &str) -> Option<String> {
        if let Some(p) = self.tasks.get(task) {
            return p.clone();
        }
        // En cas d'erreur de lecture on ne met rien en cache et on ne montre pas (voir `sees`).
        let p = rt.db.pipeline_of(PipelineChild::Task, task).await.ok()?;
        if self.tasks.len() > 5000 {
            self.tasks.clear();
        }
        self.tasks.insert(task.to_owned(), p.clone());
        p
    }

    /// Le rôle ou les droits ont pu changer depuis l'ouverture : on repart de l'identité à jour.
    pub fn update(&mut self, caller: &Caller) {
        self.caller = caller.clone();
        self.refreshed = None;
    }

    /// Cet événement peut-il être montré à ce membre ? En cas de doute (erreur de lecture), non.
    pub async fn sees(&mut self, rt: &Runtime, event: &BusEvent) -> bool {
        if restricted(&self.caller).is_none() {
            return true;
        }
        if self.refreshed.is_none_or(|at| at.elapsed() > REFRESH) {
            match hidden(rt, &self.caller).await {
                Ok(h) => {
                    self.hidden = h;
                    self.refreshed = Some(Instant::now());
                }
                Err(_) => return false,
            }
        }
        if self.hidden.is_empty() {
            return true;
        }
        let task = match event {
            BusEvent::Message { message } => Some(message.task_id.as_str()),
            BusEvent::Step { step } => Some(step.task_id.as_str()),
            BusEvent::Approval { task_id, .. } | BusEvent::Delta { task_id, .. } | BusEvent::Human { task_id, .. } | BusEvent::NodeStarted { task_id, .. } | BusEvent::NodeFinished { task_id, .. } | BusEvent::TaskFinished { task_id, .. } => Some(task_id.as_str()),
            BusEvent::Changed { entity, id, .. } => return !(entity == "pipeline" && id.as_ref().is_some_and(|i| self.hidden.contains(i))),
            BusEvent::Activity { pipeline_id, .. } => return !pipeline_id.as_ref().is_some_and(|p| self.hidden.contains(p)),
        };
        let Some(task) = task else { return true };
        match self.pipeline_of_task(rt, task).await {
            Some(p) => !self.hidden.contains(&p),
            None => true,
        }
    }
}

/// À qui le pipeline est ouvert (administrateurs).
pub async fn pipeline_access_get(state: &Runtime, pipeline_id: String) -> CommandResult<Vec<Subject>> {
    Ok(state.db.pipeline_access_get(&pipeline_id).await?)
}

/// Réserve le pipeline aux membres et groupes donnés ; une liste vide l'ouvre de nouveau à tous. Les administrateurs
/// voient toujours tout, listés ou non.
pub async fn pipeline_access_set(state: &Runtime, pipeline_id: String, subjects: Vec<Subject>) -> CommandResult<()> {
    state.db.get_pipeline(&pipeline_id).await?;
    let groups: HashSet<String> = state.db.group_list().await?.into_iter().map(|(g, _)| g.id).collect();
    for s in &subjects {
        let known = match s {
            Subject::User(id) => state.db.user_get(id).await.is_ok(),
            Subject::Group(id) => groups.contains(id),
        };
        if !known {
            return Err(CommandError::Invalid("un des membres ou groupes choisis n'existe pas".into()));
        }
    }
    Ok(state.db.pipeline_access_set(&pipeline_id, &subjects).await?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use forge_core::models::{Task, TaskStatus};
    use forge_orchestrator::events::BusEvent;
    use serde_json::{json, Value};

    use super::*;
    use crate::commands::caller::{Caller, Role};
    use crate::commands::dispatch::dispatch;
    use crate::commands::error::CommandError;
    use crate::Runtime;

    struct World {
        rt: Runtime,
        _dir: tempfile::TempDir,
        admin: Caller,
        sara: Caller,
        bob: Caller,
        secret: String,
        open: String,
        secret_task: String,
        open_task: String,
        sara_id: String,
        bob_id: String,
    }

    fn caller(id: &str, name: &str, role: Role) -> Caller {
        Caller { user_id: Some(id.into()), name: name.into(), role, team: true, client: None }
    }

    async fn task(rt: &Runtime, pipeline: &str) -> String {
        let t = Task { id: String::new(), pipeline_id: Some(pipeline.into()), agent_id: None, title: "t".into(), external_ref: None, status: TaskStatus::Succeeded, input: json!({}), output: None, error: None, created_at: chrono::Utc::now(), finished_at: None };
        rt.db.create_task(&t).await.unwrap().id
    }

    /// Deux pipelines : « Secret » (réservé à Sara) et « Ouvert ». Bob n'est pas dans la liste.
    async fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let rt = Runtime::init(dir.path()).await.unwrap();
        let (admin, sara, bob) = (rt.db.user_create("a@x.fr", "Admin", "admin", "h").await.unwrap(), rt.db.user_create("s@x.fr", "Sara", "editor", "h").await.unwrap(), rt.db.user_create("b@x.fr", "Bob", "editor", "h").await.unwrap());
        let (admin_c, sara_c, bob_c) = (caller(&admin.id, "Admin", Role::Admin), caller(&sara.id, "Sara", Role::Editor), caller(&bob.id, "Bob", Role::Editor));
        let make = |name: &'static str| {
            let (rt, admin_c) = (&rt, &admin_c);
            async move { dispatch(rt, admin_c, "pipeline_create", json!({ "name": name, "description": "", "trigger": null }), None).await.unwrap()["id"].as_str().unwrap().to_owned() }
        };
        let (secret, open) = (make("Secret").await, make("Ouvert").await);
        dispatch(&rt, &admin_c, "pipeline_access_set", json!({ "pipelineId": secret, "subjects": [{ "type": "user", "id": sara.id }] }), None).await.unwrap();
        let (secret_task, open_task) = (task(&rt, &secret).await, task(&rt, &open).await);
        World { rt, _dir: dir, admin: admin_c, sara: sara_c, bob: bob_c, secret, open, secret_task, open_task, sara_id: sara.id, bob_id: bob.id }
    }

    fn ids(v: &Value) -> Vec<String> {
        v.as_array().unwrap().iter().filter_map(|x| x["id"].as_str().map(str::to_owned)).collect()
    }

    fn not_found(r: Result<Value, CommandError>) -> bool {
        matches!(r, Err(CommandError::Db(forge_db::DbError::NotFound { .. })))
    }

    #[tokio::test]
    async fn a_restricted_pipeline_is_invisible_to_outsiders_in_lists_and_by_id() {
        let w = world().await;
        let list = dispatch(&w.rt, &w.bob, "pipeline_list", Value::Null, None).await.unwrap();
        assert_eq!(ids(&list), std::slice::from_ref(&w.open), "Bob ne voit que le pipeline ouvert");
        let own = dispatch(&w.rt, &w.sara, "pipeline_list", Value::Null, None).await.unwrap();
        assert_eq!(ids(&own).len(), 2);
        let secret = w.secret.clone();
        for (cmd, args) in [
            ("pipeline_detail", json!({ "id": secret })),
            ("pipeline_delete", json!({ "id": secret })),
            ("pipeline_exclusive_agents", json!({ "id": secret })),
            ("pipeline_agent_add", json!({ "pipelineId": secret, "agentId": "a" })),
            ("edge_add", json!({ "pipelineId": secret, "fromAgentId": "a", "toAgentId": "b", "kind": "delegation", "maxIterations": 1, "condition": null })),
            ("pipeline_run", json!({ "pipelineId": secret, "title": "t", "input": "i" })),
            ("pipeline_snapshot", json!({ "pipelineId": secret, "label": "x" })),
            ("pipeline_memory_list", json!({ "pipelineId": secret })),
            ("pipeline_memory_add", json!({ "pipelineId": secret, "content": "x" })),
            ("pipeline_memory_clear", json!({ "pipelineId": secret })),
            ("versions_list", json!({ "entityType": "pipeline", "entityId": secret })),
            ("version_runs", json!({ "pipelineId": secret })),
            ("trigger_status", json!({ "pipelineId": secret })),
        ] {
            let r = dispatch(&w.rt, &w.bob, cmd, args, None).await;
            assert!(not_found(r), "{cmd} doit répondre « introuvable »");
        }
        // Le même message que pour un pipeline qui n'existe pas : rien ne révèle son existence.
        let real = dispatch(&w.rt, &w.bob, "pipeline_detail", json!({ "id": w.secret }), None).await.unwrap_err().to_string();
        let ghost = dispatch(&w.rt, &w.bob, "pipeline_detail", json!({ "id": "absent" }), None).await.unwrap_err().to_string();
        assert_eq!(real.replace(&w.secret, "X"), ghost.replace("absent", "X"));
        let full = dispatch(&w.rt, &w.sara, "pipeline_detail", json!({ "id": w.secret }), None).await;
        assert!(full.is_ok(), "{full:?}");
        // Même déguisé en mise à jour : l'identifiant est dans l'objet.
        let detail = full.unwrap();
        let update = dispatch(&w.rt, &w.bob, "pipeline_update", json!({ "pipeline": detail["pipeline"] }), None).await;
        assert!(not_found(update), "pipeline_update");
    }

    #[tokio::test]
    async fn its_tasks_steps_and_events_are_invisible_too() {
        let w = world().await;
        let tasks = dispatch(&w.rt, &w.bob, "task_list", json!({ "limit": 50 }), None).await.unwrap();
        assert_eq!(ids(&tasks), std::slice::from_ref(&w.open_task));
        for (cmd, args) in [("task_steps", json!({ "taskId": w.secret_task })), ("task_messages", json!({ "taskId": w.secret_task })), ("task_cancel", json!({ "taskId": w.secret_task })), ("task_resume", json!({ "taskId": w.secret_task, "fromAgentId": null })), ("task_version", json!({ "taskId": w.secret_task })), ("task_delete", json!({ "taskId": w.secret_task })), ("task_started_by", json!({ "taskId": w.secret_task })), ("approval_decide", json!({ "taskId": w.secret_task, "fromAgentId": "a", "approve": true, "edited": null, "feedback": null }))] {
            let r = dispatch(&w.rt, &w.bob, cmd, args, None).await;
            assert!(not_found(r), "{cmd}");
        }
        assert!(dispatch(&w.rt, &w.bob, "task_steps", json!({ "taskId": w.open_task }), None).await.is_ok());
        assert!(dispatch(&w.rt, &w.sara, "task_steps", json!({ "taskId": w.secret_task }), None).await.is_ok());
        // Les événements : ceux du pipeline réservé ne partent pas vers Bob.
        let (mut bob, mut sara) = (Viewer::new(&w.bob), Viewer::new(&w.sara));
        let finished = |t: &str| BusEvent::TaskFinished { task_id: t.into(), status: TaskStatus::Succeeded };
        assert!(!bob.sees(&w.rt, &finished(&w.secret_task)).await);
        assert!(bob.sees(&w.rt, &finished(&w.open_task)).await);
        assert!(sara.sees(&w.rt, &finished(&w.secret_task)).await);
        let delta = BusEvent::Delta { task_id: w.secret_task.clone(), agent_id: "a".into(), text: "t".into() };
        assert!(!bob.sees(&w.rt, &delta).await);
        let changed = |entity: &str, id: &str| BusEvent::Changed { entity: entity.into(), id: Some(id.into()), by: "x".into(), client: None, version: None };
        assert!(!bob.sees(&w.rt, &changed("pipeline", &w.secret)).await);
        assert!(bob.sees(&w.rt, &changed("pipeline", &w.open)).await);
        assert!(bob.sees(&w.rt, &changed("agent", "a1")).await, "un agent n'est pas restreint");
        let activity = |p: Option<&str>| BusEvent::Activity { id: "e".into(), at: "t".into(), actor_id: None, actor_name: "x".into(), kind: "pipeline_run".into(), subject_type: "pipeline".into(), subject_id: None, subject_name: "Secret".into(), pipeline_id: p.map(str::to_owned) };
        assert!(!bob.sees(&w.rt, &activity(Some(&w.secret))).await);
        assert!(bob.sees(&w.rt, &activity(None)).await);
    }

    #[tokio::test]
    async fn a_group_member_gets_access_and_removing_the_restriction_opens_it_again() {
        let w = world().await;
        let g = dispatch(&w.rt, &w.admin, "group_create", json!({ "name": "Support" }), None).await.unwrap();
        dispatch(&w.rt, &w.admin, "group_set_members", json!({ "id": g["id"], "userIds": [w.bob_id] }), None).await.unwrap();
        dispatch(&w.rt, &w.admin, "pipeline_access_set", json!({ "pipelineId": w.secret, "subjects": [{ "type": "user", "id": w.sara_id }, { "type": "group", "id": g["id"] }] }), None).await.unwrap();
        assert!(dispatch(&w.rt, &w.bob, "pipeline_detail", json!({ "id": w.secret }), None).await.is_ok(), "par son groupe");
        dispatch(&w.rt, &w.admin, "pipeline_access_set", json!({ "pipelineId": w.secret, "subjects": [{ "type": "user", "id": w.sara_id }] }), None).await.unwrap();
        assert!(not_found(dispatch(&w.rt, &w.bob, "pipeline_detail", json!({ "id": w.secret }), None).await));
        dispatch(&w.rt, &w.admin, "pipeline_access_set", json!({ "pipelineId": w.secret, "subjects": [] }), None).await.unwrap();
        assert!(dispatch(&w.rt, &w.bob, "pipeline_detail", json!({ "id": w.secret }), None).await.is_ok(), "sans restriction, ouvert à tous");
    }

    #[tokio::test]
    async fn admins_the_api_key_and_the_local_app_always_see_everything() {
        let w = world().await;
        let api = Caller { user_id: None, name: "API".into(), role: Role::Operator, team: true, client: None };
        for who in [&w.admin, &api, &Caller::local()] {
            let list = dispatch(&w.rt, who, "pipeline_list", Value::Null, None).await.unwrap();
            assert_eq!(ids(&list).len(), 2, "{}", who.name);
        }
        assert!(Viewer::new(&w.admin).sees(&w.rt, &BusEvent::TaskFinished { task_id: w.secret_task.clone(), status: TaskStatus::Succeeded }).await);
    }

    #[tokio::test]
    async fn only_admins_read_or_change_who_may_see_a_pipeline() {
        let w = world().await;
        for cmd in ["pipeline_access_get", "pipeline_access_set"] {
            let r = dispatch(&w.rt, &w.sara, cmd, json!({ "pipelineId": w.secret, "subjects": [] }), None).await;
            assert!(matches!(r, Err(CommandError::Forbidden(_))), "{cmd}");
        }
        let got = dispatch(&w.rt, &w.admin, "pipeline_access_get", json!({ "pipelineId": w.secret }), None).await.unwrap();
        assert_eq!(got, json!([{ "type": "user", "id": w.sara_id }]));
        let bad = dispatch(&w.rt, &w.admin, "pipeline_access_set", json!({ "pipelineId": w.secret, "subjects": [{ "type": "user", "id": "inconnu" }] }), None).await;
        assert!(matches!(bad, Err(CommandError::Invalid(_))), "un membre qui n'existe pas est refusé");
    }

    #[tokio::test]
    async fn the_assistant_and_per_pipeline_settings_do_not_leak_a_restricted_pipeline() {
        let w = world().await;
        let r = dispatch(&w.rt, &w.bob, "assistant_send", json!({ "sessionId": "s", "message": "liste tout" }), None).await;
        assert!(matches!(r, Err(CommandError::Forbidden(_))), "{r:?}");
        let r = dispatch(&w.rt, &w.bob, "agent_test", json!({ "agent": { "id": forge_orchestrator::builder_tools::ASSISTANT_ID }, "input": "x" }), None).await;
        assert!(matches!(r, Err(CommandError::Forbidden(_))), "{r:?}");
        for cmd in ["settings_get", "settings_set"] {
            for key in ["pipeline_params", "pipeline_goal", "guardrails", "eval"] {
                let r = dispatch(&w.rt, &w.bob, cmd, json!({ "key": format!("{key}:{}", w.secret), "value": {} }), None).await;
                assert!(not_found(r), "{cmd} {key}");
            }
        }
        let open = dispatch(&w.rt, &w.bob, "settings_get", json!({ "key": format!("pipeline_params:{}", w.open) }), None).await;
        assert!(open.is_ok(), "{open:?}");
        let sara = dispatch(&w.rt, &w.sara, "settings_get", json!({ "key": format!("pipeline_params:{}", w.secret) }), None).await;
        assert!(sara.is_ok(), "{sara:?}");
    }

    #[tokio::test]
    async fn files_of_a_restricted_run_are_neither_listed_nor_readable_by_path() {
        let w = world().await;
        for path in [format!("runs/{}/out.txt", w.secret_task), format!("./runs\\{}\\out.txt", w.secret_task)] {
            let r = dispatch(&w.rt, &w.bob, "workspace_file", json!({ "path": path }), None).await;
            assert!(not_found(r), "{path}");
        }
        let mut usage = json!({ "runs_dir": "r", "total_bytes": 30, "runs": [{ "task_id": w.secret_task, "bytes": 10 }, { "task_id": w.open_task, "bytes": 20 }] });
        filter_result(&w.rt, &w.bob, "workspace_usage", &mut usage).await.unwrap();
        assert_eq!(usage["runs"].as_array().unwrap().len(), 1);
        assert_eq!(usage["runs"][0]["task_id"], json!(w.open_task));
        assert_eq!(usage["total_bytes"], json!(20));
    }

    #[tokio::test]
    async fn a_demoted_admin_stops_receiving_restricted_events_on_an_open_connection() {
        let w = world().await;
        let mut viewer = Viewer::new(&w.admin);
        let finished = BusEvent::TaskFinished { task_id: w.secret_task.clone(), status: TaskStatus::Succeeded };
        assert!(viewer.sees(&w.rt, &finished).await);
        viewer.update(&w.bob);
        assert!(!viewer.sees(&w.rt, &finished).await);
    }

    #[tokio::test]
    async fn deleting_the_only_group_of_a_pipeline_is_refused_instead_of_opening_it_to_everyone() {
        let w = world().await;
        let g = dispatch(&w.rt, &w.admin, "group_create", json!({ "name": "Direction" }), None).await.unwrap();
        dispatch(&w.rt, &w.admin, "pipeline_access_set", json!({ "pipelineId": w.secret, "subjects": [{ "type": "group", "id": g["id"] }] }), None).await.unwrap();
        let refused = dispatch(&w.rt, &w.admin, "group_delete", json!({ "id": g["id"] }), None).await;
        assert!(matches!(refused, Err(CommandError::Invalid(_))), "{refused:?}");
        assert!(not_found(dispatch(&w.rt, &w.bob, "pipeline_detail", json!({ "id": w.secret }), None).await), "toujours réservé");
        // Avec un autre accès listé, la suppression passe.
        dispatch(&w.rt, &w.admin, "pipeline_access_set", json!({ "pipelineId": w.secret, "subjects": [{ "type": "user", "id": w.sara_id }, { "type": "group", "id": g["id"] }] }), None).await.unwrap();
        dispatch(&w.rt, &w.admin, "group_delete", json!({ "id": g["id"] }), None).await.unwrap();
        assert!(not_found(dispatch(&w.rt, &w.bob, "pipeline_detail", json!({ "id": w.secret }), None).await));
    }

    #[tokio::test]
    async fn activity_of_a_restricted_pipeline_is_filtered() {
        let w = world().await;
        dispatch(&w.rt, &w.sara, "pipeline_run", json!({ "pipelineId": w.secret, "title": "t", "input": "i" }), None).await.ok();
        w.rt.db.activity_add(&forge_db::activity::NewActivity { actor_id: None, actor_name: "Sara".into(), kind: "pipeline_run".into(), subject_type: "pipeline".into(), subject_id: Some(w.secret.clone()), subject_name: "Secret".into(), pipeline_id: Some(w.secret.clone()) }).await.unwrap();
        let bob = dispatch(&w.rt, &w.bob, "activity_list", json!({ "limit": 100, "before": null }), None).await.unwrap();
        assert!(bob.as_array().unwrap().iter().all(|e| e["pipeline_id"].as_str() != Some(&w.secret)), "{bob}");
        let sara = dispatch(&w.rt, &w.sara, "activity_list", json!({ "limit": 100, "before": null }), None).await.unwrap();
        assert!(sara.as_array().unwrap().iter().any(|e| e["pipeline_id"].as_str() == Some(&w.secret)));
    }
}
