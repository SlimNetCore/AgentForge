//! Point d'entrée unique des commandes : l'application de bureau (Tauri) et le serveur d'équipe (HTTP)
//! appellent tous deux `dispatch`, avec les mêmes noms et les mêmes arguments JSON.

use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use super::caller::{Caller, Permission};
use super::error::{CommandError, CommandResult};
use super::{knowledge, table};
use crate::Runtime;

/// Reçoit les événements d'une commande en flux ; renvoie `false` quand plus personne n'écoute.
pub type Sink = Arc<dyn Fn(Value) -> bool + Send + Sync>;

/// Commandes qui émettent des événements pendant leur exécution.
pub const STREAMS: &[&str] = &["kb_index", "chat_send"];

/// Fermées sur un espace d'équipe : elles lisent ou écrivent à un chemin choisi par l'appelant sur la machine
/// qui héberge le moteur, ou ouvrent une fenêtre sur son écran.
const LOCAL_ONLY: &[&str] = &["backup_restore", "kb_open_source", "app_export", "app_export_start", "package_export", "package_list", "pipeline_export", "pipeline_import"];
/// Réservées à un espace d'équipe.
const TEAM_ONLY: &[&str] = &["user_list", "user_create", "user_update", "user_reset_password", "me_change_password"];
/// Fournisseur qui passe par l'abonnement personnel de la machine : il servirait à tous les membres.
const PERSONAL_PROVIDER: &str = "claude_code";

/// Ramène le chemin d'une source de connaissance dans l'espace de travail du serveur, ou le refuse.
fn confine(rt: &Runtime, path: &str) -> CommandResult<String> {
    use std::path::{Component, Path};
    let outside = || CommandError::Forbidden("sur un espace d'équipe, le dossier doit se trouver dans l'espace de travail du serveur (chemin relatif, sans « .. »)".into());
    let given = Path::new(path.trim());
    if path.trim().is_empty() || given.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(outside());
    }
    let full = if given.is_absolute() { given.to_path_buf() } else { rt.default_workspace.join(given) };
    if !full.starts_with(&rt.default_workspace) {
        return Err(outside());
    }
    Ok(full.to_string_lossy().into_owned())
}

fn admin_only(what: &str) -> CommandError {
    CommandError::Forbidden(format!("{what} : réservé aux administrateurs de l'espace"))
}

/// Déclencheur d'un pipeline : un dossier surveillé reste dans l'espace de travail du serveur ; une boîte aux
/// lettres (dont le mot de passe est enregistré) n'est choisie ou déplacée que par un administrateur.
async fn trigger_rules(rt: &Runtime, caller: &Caller, pipeline_id: Option<&str>, trigger: &mut Value) -> CommandResult<()> {
    match trigger.get("type").and_then(Value::as_str) {
        Some("folder_watch") => {
            let path = trigger.get("path").and_then(Value::as_str).unwrap_or_default().to_owned();
            trigger["path"] = Value::String(confine(rt, &path)?);
        }
        Some("email") if !caller.allows(Permission::Admin) => {
            let stored = match pipeline_id {
                Some(id) => Some(rt.db.get_pipeline(id).await?.trigger),
                None => None,
            };
            if stored.as_ref() != Some(trigger) {
                return Err(admin_only("choisir la boîte aux lettres d'un déclencheur"));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Masque les valeurs d'environnement des serveurs MCP (souvent des jetons) pour qui n'administre pas l'espace.
fn mask_mcp_env(settings: &mut Value) {
    let servers = settings.get_mut("servers").and_then(Value::as_array_mut);
    for env in servers.into_iter().flatten().filter_map(|s| s.get_mut("env")).filter_map(Value::as_object_mut) {
        env.values_mut().for_each(|v| *v = Value::String(String::new()));
    }
}

/// Ce qu'un espace d'équipe interdit ou réécrit avant d'exécuter une commande.
async fn team_rules(rt: &Runtime, caller: &Caller, cmd: &str, args: &mut Value) -> CommandResult<()> {
    let admin = caller.allows(Permission::Admin);
    let key = args.get("key").and_then(Value::as_str).unwrap_or_default().to_owned();
    match cmd {
        // Réglages de l'espace (sans « : ») et états internes des déclencheurs : administrateurs. Les réglages
        // rattachés à un pipeline ou un agent (« pipeline_params:<id> »…) suivent le droit de modifier.
        "settings_set" if !admin && (!key.contains(':') || key.starts_with("trigger_")) => return Err(admin_only("les réglages de l'espace")),
        "settings_get" if !admin && (key.starts_with("trigger_seen:") || key.starts_with("trigger_state:")) => return Err(admin_only("l'état interne des déclencheurs")),
        "package_preview" if !admin => args["includeEnv"] = Value::Bool(false),
        // L'Assistant de la plateforme crée et modifie agents et pipelines.
        "agent_test" if !caller.allows(Permission::Edit) && args.pointer("/agent/id").and_then(Value::as_str) == Some(forge_orchestrator::builder_tools::ASSISTANT_ID) => {
            return Err(CommandError::Forbidden(format!("votre rôle ({}) ne permet pas cette action", caller.role.as_str())));
        }
        // Le propriétaire d'une session est celui qui appelle : il ne se choisit pas dans la requête.
        _ if cmd.starts_with("assistant_session_") || cmd.starts_with("assistant_turn_") || cmd == "assistant_send" || cmd.starts_with("kb_conv_") => {
            if !args.is_object() {
                *args = serde_json::json!({});
            }
            args["owner"] = Value::String(caller.user_id.clone().unwrap_or_default());
            // En équipe, l'Assistant demande avant de modifier, sauf choix contraire.
            if cmd == "assistant_session_create" && args.get("mode").is_none_or(Value::is_null) {
                args["mode"] = Value::String("ask".into());
            }
        }
        // Les tâches d'une conversation de l'Assistant suivent la conversation, quelle que soit la commande.
        "task_steps" | "task_messages" | "task_version" | "workspace_file" => {
            if let Some(task) = args.get("taskId").and_then(Value::as_str) {
                super::lab::ensure_task_access(rt, &caller.user_id.clone().unwrap_or_default(), task, false).await?;
            }
        }
        "task_cancel" | "task_resume" | "task_delete" | "approval_decide" => {
            let task = args.get("taskId").and_then(Value::as_str).unwrap_or_default();
            super::lab::ensure_task_access(rt, &caller.user_id.clone().unwrap_or_default(), task, true).await?;
        }
        // Seul le membre dont l'Assistant travaille répond à ses demandes d'accord.
        "human_answer" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            super::lab::ensure_may_answer(rt, &caller.user_id.clone().unwrap_or_default(), id).await?;
        }
        "pipeline_create" => {
            if let Some(trigger) = args.get_mut("trigger") {
                trigger_rules(rt, caller, None, trigger).await?;
            }
        }
        // Un paquet importé ne contourne pas les règles des déclencheurs.
        "pipeline_import_data" => {
            let count = args.pointer("/package/pipelines").and_then(Value::as_array).map_or(0, Vec::len);
            for n in 0..count {
                if let Some(trigger) = args.pointer_mut(&format!("/package/pipelines/{n}/pipeline/trigger")) {
                    trigger_rules(rt, caller, None, trigger).await?;
                }
            }
        }
        "pipeline_update" => {
            let id = args.pointer("/pipeline/id").and_then(Value::as_str).map(str::to_owned);
            if let Some(trigger) = args.pointer_mut("/pipeline/trigger") {
                trigger_rules(rt, caller, id.as_deref(), trigger).await?;
            }
        }
        // Le jeton Confluence est enregistré : l'adresse où il part se choisit entre administrateurs.
        "kb_create" | "kb_update" if !admin && args.pointer("/source/type").and_then(Value::as_str) == Some("confluence") => {
            return Err(admin_only("relier une base de connaissance à Confluence"));
        }
        _ => {}
    }
    if LOCAL_ONLY.contains(&cmd) {
        return Err(CommandError::Unavailable("cette action n'existe que dans l'application en mode local".into()));
    }
    if matches!(cmd, "secret_set" | "secret_delete") && !rt.secrets.is_encrypted_file() {
        return Err(CommandError::Unavailable("le serveur n'accepte pas de secrets depuis l'interface : démarrez-le avec AGENTFORGE_MASTER_KEY".into()));
    }
    let provider = |v: &Value| v.get("provider").and_then(Value::as_str) == Some(PERSONAL_PROVIDER);
    // Enregistrer un agent « abonnement » est permis : ses exécutions passent par l'application du membre qui les lance.
    // Les appels directs du serveur (test d'agent, liste des modèles, chat…) restent refusés : ils n'ont pas de lanceur.
    let saving_agent = matches!(cmd, "agent_create" | "agent_update");
    if !saving_agent && (provider(args) || args.get("agent").is_some_and(provider)) {
        return Err(CommandError::Unavailable("« Claude Code (abonnement) » ne sert, sur un espace d'équipe, qu'aux pipelines que vous lancez depuis votre application : choisissez un fournisseur avec une clé d'API pour cet usage".into()));
    }
    if matches!(cmd, "kb_create" | "kb_update")
        && let Some(source) = args.get_mut("source")
        && matches!(source.get("type").and_then(Value::as_str), Some("folder" | "git"))
    {
        let path = source.get("path").and_then(Value::as_str).unwrap_or_default().to_owned();
        source["path"] = Value::String(confine(rt, &path)?);
    }
    Ok(())
}

pub(super) fn parse<T: DeserializeOwned>(cmd: &str, args: Value) -> CommandResult<T> {
    // Une commande sans argument est souvent appelée sans corps.
    let args = if args.is_null() { Value::Object(serde_json::Map::new()) } else { args };
    serde_json::from_value(args).map_err(|e| CommandError::Invalid(format!("arguments de « {cmd} » invalides : {e}")))
}

pub(super) fn out<T: Serialize>(value: T) -> CommandResult<Value> {
    serde_json::to_value(value).map_err(|e| CommandError::Invalid(format!("résultat non sérialisable : {e}")))
}

/// Permission exigée par une commande ; `None` si elle n'existe pas.
pub fn permission_of(cmd: &str) -> Option<Permission> {
    if STREAMS.contains(&cmd) || cmd == "chat_cancel" {
        return Some(Permission::Run);
    }
    if cmd == "me_change_password" {
        return Some(Permission::Read);
    }
    table::table_permission(cmd)
}

/// Famille de données touchée par une commande d'écriture, telle qu'annoncée aux autres membres.
fn changed_entity(cmd: &str) -> &'static str {
    match cmd.split('_').next().unwrap_or_default() {
        "agent" => "agent",
        "pipeline" | "edge" => "pipeline",
        "skill" => "skill",
        "kb" => "knowledge",
        "settings" => "setting",
        "user" => "member",
        "assistant" => "assistant",
        _ => "other",
    }
}

/// Identifiant de l'élément modifié, lu dans les arguments de la commande.
fn changed_id(entity: &str, args: &Value) -> Option<String> {
    let paths: &[&str] = match entity {
        "agent" => &["/agent/id", "/agentId", "/id"],
        "pipeline" => &["/pipeline/id", "/pipelineId", "/id"],
        "setting" => &["/key"],
        _ => &["/id"],
    };
    paths.iter().find_map(|p| args.pointer(p).and_then(Value::as_str)).filter(|id| !id.is_empty()).map(str::to_owned)
}

/// Exécute une commande pour `caller`. `sink` reçoit les événements des commandes en flux. Sur un espace d'équipe,
/// une écriture réussie est annoncée aux autres membres (type, identifiant, auteur ; jamais le contenu).
pub async fn dispatch(rt: &Runtime, caller: &Caller, cmd: &str, args: Value, sink: Option<Sink>) -> CommandResult<Value> {
    // Les conversations de l'Assistant ne regardent pas les collègues : rien n'est annoncé pour elles.
    // Une commande réservée aux administrateurs peut ne faire que lire (liste des membres, des invitations…) : rien à annoncer.
    let reads = ["_list", "_get", "_export", "_test", "_preview"].iter().any(|suffix| cmd.ends_with(suffix)) || matches!(cmd, "backup_now" | "sandbox_status" | "pipeline_export_data");
    let writes = caller.team && !reads && matches!(permission_of(cmd), Some(Permission::Edit | Permission::Admin)) && !cmd.starts_with("assistant_") && !cmd.starts_with("kb_conv_");
    let entity = changed_entity(cmd);
    let known_id = if writes { changed_id(entity, &args) } else { None };
    // Actions que le fil d'activité garde : les écritures (sauf le glissement d'un agent) et les actions sur les exécutions.
    let run_action = matches!(cmd, "pipeline_run" | "task_cancel" | "task_resume" | "approval_decide" | "human_answer");
    let recorded = caller.team && (run_action || (writes && cmd != "agent_move"));
    let task_arg = if run_action && cmd != "pipeline_run" { args.get("taskId").and_then(Value::as_str).map(str::to_owned) } else { None };
    let pipeline_arg = if cmd == "pipeline_run" { args.get("pipelineId").and_then(Value::as_str).map(str::to_owned) } else { None };
    let mut result = execute(rt, caller, cmd, args, sink).await?;
    if caller.team {
        super::access::filter_result(rt, caller, cmd, &mut result).await?;
    }
    // La liste des tâches ne montre pas les conversations des collègues.
    if caller.team && cmd == "task_list" && let Some(items) = result.as_array_mut() {
        let hidden = rt.db.assistant_foreign_tasks(&caller.user_id.clone().unwrap_or_default()).await?;
        items.retain(|t| t.get("id").and_then(Value::as_str).is_none_or(|id| !hidden.contains(id)));
    }
    // Une demande de validation sans rien en attente (autre membre arrivé avant) n'a rien changé : pas de ligne.
    if recorded && !(cmd == "approval_decide" && result == Value::Bool(false)) {
        let id = known_id.clone().or_else(|| result.get("id").and_then(Value::as_str).map(str::to_owned));
        let (kind_of, id, name, pipeline) = match (&task_arg, &pipeline_arg) {
            (Some(task), _) => super::activity::subject(rt, cmd, entity, None, Some(task)).await,
            (None, Some(p)) => super::activity::subject(rt, cmd, "pipeline", Some(p), None).await,
            _ => super::activity::subject(rt, cmd, entity, id.as_deref(), None).await,
        };
        super::activity::record(rt, forge_db::activity::NewActivity { actor_id: caller.user_id.clone(), actor_name: caller.name.clone(), kind: cmd.to_owned(), subject_type: kind_of, subject_id: id, subject_name: name, pipeline_id: pipeline }).await;
    }
    if writes {
        // Une création ne connaît son identifiant qu'après coup.
        let id = known_id.or_else(|| result.get("id").and_then(Value::as_str).map(str::to_owned));
        rt.bus.publish(forge_orchestrator::events::BusEvent::Changed { entity: entity.to_owned(), id, by: caller.name.clone(), client: caller.client.clone(), version: result.get("version").and_then(Value::as_i64) });
    }
    Ok(result)
}

async fn execute(rt: &Runtime, caller: &Caller, cmd: &str, mut args: Value, sink: Option<Sink>) -> CommandResult<Value> {
    let Some(needed) = permission_of(cmd) else { return Err(CommandError::Unknown(cmd.to_owned())) };
    if !caller.allows(needed) {
        return Err(CommandError::Forbidden(format!("votre rôle ({}) ne permet pas cette action", caller.role.as_str())));
    }
    if caller.team {
        team_rules(rt, caller, cmd, &mut args).await?;
        // Un pipeline réservé à d'autres est « introuvable », comme s'il n'existait pas.
        super::access::guard(rt, caller, cmd, &args).await?;
    } else if TEAM_ONLY.contains(&cmd) {
        return Err(CommandError::Unavailable("la gestion des membres n'existe que sur un espace d'équipe".into()));
    }
    let sink = || sink.clone().unwrap_or_else(|| Arc::new(|_| true));
    match cmd {
        "me_change_password" => {
            #[derive(serde::Deserialize)]
            struct Args {
                current: String,
                new: String,
            }
            let a: Args = parse(cmd, args)?;
            out(super::users::me_change_password(rt, caller, a.current, a.new).await?)
        }
        // Sur un espace d'équipe, une écriture partie d'une version dépassée est refusée.
        "agent_update" if caller.team => {
            #[derive(serde::Deserialize)]
            struct Args {
                agent: forge_core::models::Agent,
            }
            let a: Args = parse(cmd, args)?;
            out(super::agents::agent_update_checked(rt, a.agent).await?)
        }
        "activity_list" if caller.team => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Args {
                limit: Option<i64>,
                before: Option<String>,
            }
            let a: Args = parse(cmd, args)?;
            out(super::access::activity_page(rt, caller, a.limit, a.before).await?)
        }
        "pipeline_update" if caller.team => {
            #[derive(serde::Deserialize)]
            struct Args {
                pipeline: forge_core::models::Pipeline,
            }
            let a: Args = parse(cmd, args)?;
            out(super::pipelines::pipeline_update_checked(rt, a.pipeline).await?)
        }
        "settings_get" if caller.team && !caller.allows(Permission::Admin) => {
            let mcp = args.get("key").and_then(Value::as_str) == Some("mcp_servers");
            let mut value = Box::pin(table::run(rt, cmd, args)).await?;
            if mcp {
                mask_mcp_env(&mut value);
            }
            Ok(value)
        }
        // Reprendre une exécution la rend à celui qui la reprend : son abonnement, pas celui de l'ancien lanceur.
        // Une exécution déjà en cours garde son lanceur (la commande sera refusée plus loin).
        "task_resume" if caller.team => {
            let task = args.get("taskId").and_then(Value::as_str).unwrap_or_default().to_owned();
            if !task.is_empty() && !rt.orchestrator.is_running(&task) {
                rt.db.set_task_started_user(&task, caller.user_id.as_deref().unwrap_or_default()).await?;
            }
            Box::pin(table::run(rt, cmd, args)).await
        }
        "pipeline_run" if caller.team => {
            let task = Box::pin(table::run(rt, cmd, args)).await?;
            if let Some(id) = task.get("id").and_then(Value::as_str) {
                rt.db.set_task_started_by(id, &caller.name).await?;
                if let Some(user) = &caller.user_id {
                    rt.db.set_task_started_user(id, user).await?;
                }
            }
            Ok(task)
        }
        "kb_index" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Args {
                kb_id: String,
            }
            let a: Args = parse(cmd, args)?;
            out(knowledge::kb_index(rt, a.kb_id, sink()).await?)
        }
        "chat_send" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Args {
                agent_id: String,
                history: Vec<forge_core::llm::ChatMessage>,
                question: String,
                files: Option<Vec<String>>,
                wide: Option<bool>,
                kbs: Option<Vec<String>>,
                rerank: Option<bool>,
                request_id: Option<String>,
            }
            let a: Args = parse(cmd, args)?;
            // Le serveur n'appelle jamais lui-même le CLI d'un abonnement : seules les exécutions de pipeline sont relayées.
            if caller.team && rt.db.get_agent(&a.agent_id).await?.provider == forge_core::models::LlmProvider::ClaudeCode {
                return Err(CommandError::Unavailable("« Claude Code (abonnement) » n'est pas disponible pour le chat : il sert aux pipelines que vous lancez depuis votre application. Choisissez un fournisseur avec une clé d'API".into()));
            }
            let requester = caller.user_id.clone().unwrap_or_else(|| caller.name.clone());
            let options = knowledge::ChatOptions {
                files: a.files.unwrap_or_default(),
                wide: a.wide.unwrap_or(false),
                kbs: a.kbs.unwrap_or_default(),
                rerank: a.rerank.unwrap_or(false),
                request: a.request_id.filter(|id| !id.is_empty()).map(|id| (id, requester)),
            };
            out(knowledge::chat_send(rt, a.agent_id, a.history, a.question, options, sink()).await?)
        }
        "chat_cancel" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Args {
                request_id: String,
            }
            let a: Args = parse(cmd, args)?;
            let requester = caller.user_id.clone().unwrap_or_else(|| caller.name.clone());
            out(knowledge::chat_cancel(&a.request_id, &requester))
        }
        // Le futur de la table porte un bras par commande : on le met sur le tas.
        _ => Box::pin(table::run(rt, cmd, args)).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::caller::Role;

    #[tokio::test]
    async fn dispatch_runs_known_commands_and_rejects_the_rest() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let me = Caller::local();
        assert_eq!(dispatch(&rt, &me, "agent_list", Value::Null, None).await?, serde_json::json!([]));
        assert!(matches!(dispatch(&rt, &me, "nope", Value::Null, None).await, Err(CommandError::Unknown(_))));
        let missing = dispatch(&rt, &me, "agent_get", serde_json::json!({}), None).await;
        assert!(matches!(&missing, Err(CommandError::Invalid(m)) if m.contains("id")), "{missing:?}");
        let wrong = dispatch(&rt, &me, "task_list", serde_json::json!({ "limit": "dix" }), None).await;
        assert!(matches!(wrong, Err(CommandError::Invalid(_))));
        Ok(())
    }

    #[tokio::test]
    async fn a_viewer_cannot_write() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let viewer = Caller { user_id: Some("u".into()), name: "V".into(), role: Role::Viewer, team: true, client: None };
        assert!(dispatch(&rt, &viewer, "agent_list", Value::Null, None).await.is_ok());
        assert!(matches!(dispatch(&rt, &viewer, "agent_delete", serde_json::json!({ "id": "x" }), None).await, Err(CommandError::Forbidden(_))));
        assert!(matches!(dispatch(&rt, &viewer, "pipeline_run", serde_json::json!({}), None).await, Err(CommandError::Forbidden(_))));
        Ok(())
    }

    fn member(role: Role) -> Caller {
        Caller { user_id: Some("u".into()), name: "Membre".into(), role, team: true, client: None }
    }

    #[tokio::test]
    async fn each_role_gets_exactly_its_permissions() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        // Une commande par permission : lire, lancer, modifier, administrer.
        let probes = [("agent_list", Permission::Read), ("task_cancel", Permission::Run), ("agent_delete", Permission::Edit), ("secret_set", Permission::Admin)];
        for (cmd, needed) in probes {
            assert_eq!(permission_of(cmd), Some(needed), "{cmd}");
        }
        let allowed = [(Role::Viewer, 1), (Role::Operator, 2), (Role::Editor, 3), (Role::Admin, 4)];
        for (role, count) in allowed {
            for (i, (cmd, _)) in probes.iter().enumerate() {
                let result = dispatch(&rt, &member(role), cmd, serde_json::json!({ "id": "x", "taskId": "x", "key": "k", "value": 1 }), None).await;
                assert_eq!(!matches!(result, Err(CommandError::Forbidden(_))), i < count, "{role:?} {cmd}");
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_team_space_closes_what_belongs_to_one_machine() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let admin = member(Role::Admin);
        let unavailable = |r: CommandResult<Value>| matches!(r, Err(CommandError::Unavailable(_)));
        assert!(unavailable(dispatch(&rt, &admin, "backup_restore", serde_json::json!({ "file": "x.db" }), None).await));
        assert!(unavailable(dispatch(&rt, &admin, "pipeline_import", serde_json::json!({ "dir": "C:/" }), None).await));
        // Sans clé maîtresse, pas de secret saisi depuis l'interface.
        assert!(unavailable(dispatch(&rt, &admin, "secret_set", serde_json::json!({ "key": "llm:x", "value": "v" }), None).await));
        assert!(unavailable(dispatch(&rt, &admin, "llm_models", serde_json::json!({ "provider": "claude_code" }), None).await));
        assert!(unavailable(dispatch(&rt, &admin, "agent_test", serde_json::json!({ "agent": { "provider": "claude_code" }, "input": "x" }), None).await));
        // En local, la gestion des membres n'existe pas.
        assert!(unavailable(dispatch(&rt, &Caller::local(), "user_list", Value::Null, None).await));
        Ok(())
    }

    #[tokio::test]
    async fn knowledge_folders_stay_inside_the_server_workspace() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        assert!(confine(&rt, "docs/projet")?.starts_with(&*rt.default_workspace.to_string_lossy()));
        assert!(confine(&rt, &rt.default_workspace.join("a").to_string_lossy()).is_ok());
        for bad in ["../ailleurs", "docs/../../etc", "", if cfg!(windows) { "C:\\Windows" } else { "/etc" }] {
            assert!(matches!(confine(&rt, bad), Err(CommandError::Forbidden(_))), "{bad}");
        }
        let kb = serde_json::json!({ "name": "K", "scope": "global", "source": { "type": "folder", "path": "../x" }, "embeddingSpec": "x" });
        assert!(matches!(dispatch(&rt, &member(Role::Editor), "kb_create", kb, None).await, Err(CommandError::Forbidden(_))));
        Ok(())
    }

    #[tokio::test]
    async fn a_run_started_by_a_member_remembers_the_member_account_and_an_api_key_run_does_not() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let sara = rt.db.user_create("sara@x.fr", "Sara", "operator", "h").await?;
        let p = rt.db.create_pipeline(&forge_core::models::Pipeline { version: 1, id: String::new(), name: "p".into(), description: String::new(), enabled: true, trigger: serde_json::json!({}), created_at: chrono::Utc::now() }).await?;
        let by = |id: Option<&str>, name: &str| Caller { user_id: id.map(str::to_owned), name: name.into(), role: Role::Operator, team: true, client: None };
        let run = |who: Caller| {
            let (rt, pid) = (&rt, p.id.clone());
            async move { dispatch(rt, &who, "pipeline_run", serde_json::json!({ "pipelineId": pid, "title": "t", "input": "x" }), None).await }
        };
        let mine = run(by(Some(&sara.id), "Sara")).await?;
        let task_id = mine["id"].as_str().unwrap_or_default().to_owned();
        assert_eq!(rt.db.task_started_user(&task_id).await?.as_deref(), Some(sara.id.as_str()));
        let api = run(by(None, "API")).await?;
        assert_eq!(rt.db.task_started_user(api["id"].as_str().unwrap_or_default()).await?, None);
        Ok(())
    }

    fn draft(name: &str, prompt: &str) -> Value {
        serde_json::json!({ "id": "", "name": name, "role": "dev", "system_prompt": prompt, "provider": "ollama", "model": "m", "temperature": 0.0, "max_iterations": 1, "pos_x": 0.0, "pos_y": 0.0, "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z" })
    }

    fn member_named(id: &str, name: &str, role: Role) -> Caller {
        Caller { user_id: Some(id.into()), name: name.into(), role, team: true, client: None }
    }

    async fn team_rt() -> anyhow::Result<(Runtime, tempfile::TempDir)> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        Ok((rt, dir))
    }

    #[tokio::test]
    async fn a_write_is_recorded_with_its_author_and_object_name_and_never_its_content() -> anyhow::Result<()> {
        let (rt, _dir) = team_rt().await?;
        let sara = member_named("u1", "Sara", Role::Editor);
        let mut bus = rt.bus.subscribe();
        dispatch(&rt, &sara, "agent_create", serde_json::json!({ "agent": draft("Dev", "SECRET-XYZ") }), None).await?;
        let list = rt.db.activity_list(10, None).await?;
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].actor_name.as_str(), list[0].kind.as_str(), list[0].subject_type.as_str(), list[0].subject_name.as_str()), ("Sara", "agent_create", "agent", "Dev"));
        assert!(!format!("{list:?}").contains("SECRET-XYZ"), "jamais le contenu");
        let mut live = false;
        while let Ok(e) = bus.try_recv() {
            live |= matches!(e, forge_orchestrator::events::BusEvent::Activity { ref kind, .. } if kind == "agent_create");
        }
        assert!(live, "l'entrée est aussi diffusée");
        Ok(())
    }

    #[tokio::test]
    async fn a_run_and_a_cancel_are_recorded_and_an_unanswered_approval_is_not() -> anyhow::Result<()> {
        let (rt, _dir) = team_rt().await?;
        let amine = member_named("u2", "Amine", Role::Operator);
        let p = rt.db.create_pipeline(&forge_core::models::Pipeline { version: 1, id: String::new(), name: "Support".into(), description: String::new(), enabled: true, trigger: serde_json::json!({}), created_at: chrono::Utc::now() }).await?;
        let task = dispatch(&rt, &amine, "pipeline_run", serde_json::json!({ "pipelineId": p.id, "title": "t", "input": "x" }), None).await?;
        let task_id = task["id"].as_str().unwrap_or_default().to_owned();
        dispatch(&rt, &amine, "task_cancel", serde_json::json!({ "taskId": task_id }), None).await?;
        let no_approval = dispatch(&rt, &amine, "approval_decide", serde_json::json!({ "taskId": task_id, "fromAgentId": "a", "approve": true }), None).await?;
        assert_eq!(no_approval, Value::Bool(false));
        let kinds: Vec<(String, String, Option<String>)> = rt.db.activity_list(10, None).await?.into_iter().map(|e| (e.kind, e.subject_name, e.pipeline_id)).collect();
        assert_eq!(kinds, [("task_cancel".into(), "Support".into(), Some(p.id.clone())), ("pipeline_run".into(), "Support".into(), Some(p.id.clone()))]);
        Ok(())
    }

    #[tokio::test]
    async fn nothing_is_recorded_in_local_mode_nor_for_conversations_nor_for_dragging() -> anyhow::Result<()> {
        let (rt, _dir) = team_rt().await?;
        dispatch(&rt, &Caller::local(), "agent_create", serde_json::json!({ "agent": draft("Dev", "x") }), None).await?;
        assert!(rt.db.activity_list(10, None).await?.is_empty(), "mode local");
        let sara = member_named("u1", "Sara", Role::Editor);
        dispatch(&rt, &sara, "kb_conv_save", serde_json::json!({ "agentId": "a", "title": "t", "data": { "msgs": [] } }), None).await?;
        let agent = dispatch(&rt, &sara, "agent_create", serde_json::json!({ "agent": draft("Dev", "x") }), None).await?;
        dispatch(&rt, &sara, "agent_move", serde_json::json!({ "id": agent["id"], "posX": 5.0, "posY": 6.0 }), None).await?;
        let kinds: Vec<String> = rt.db.activity_list(10, None).await?.into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["agent_create"], "ni conversation ni glissement");
        Ok(())
    }

    #[tokio::test]
    async fn reading_with_an_admin_command_records_and_announces_nothing() -> anyhow::Result<()> {
        use forge_orchestrator::events::BusEvent;
        let (rt, _dir) = team_rt().await?;
        let mut bus = rt.bus.subscribe();
        let admin = member_named("u1", "Sara", Role::Admin);
        for cmd in ["user_list", "group_list", "invitation_list", "pipeline_access_get"] {
            dispatch(&rt, &admin, cmd, serde_json::json!({ "pipelineId": "p" }), None).await.ok();
        }
        assert!(rt.db.activity_list(10, None).await?.is_empty(), "une lecture n'est pas une action");
        assert!(!matches!(bus.try_recv(), Ok(BusEvent::Changed { .. } | BusEvent::Activity { .. })));
        Ok(())
    }

    #[tokio::test]
    async fn a_burst_of_identical_edits_makes_one_entry() -> anyhow::Result<()> {
        let (rt, _dir) = team_rt().await?;
        let sara = member_named("u1", "Sara", Role::Editor);
        let created = dispatch(&rt, &sara, "agent_create", serde_json::json!({ "agent": draft("Dev", "v1") }), None).await?;
        let mut a = created.clone();
        for prompt in ["v2", "v3", "v4"] {
            a["system_prompt"] = prompt.into();
            let updated = dispatch(&rt, &sara, "agent_update", serde_json::json!({ "agent": a }), None).await?;
            a = updated;
        }
        let kinds: Vec<String> = rt.db.activity_list(10, None).await?.into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["agent_update", "agent_create"], "trois enregistrements d'affilée : une seule ligne");
        Ok(())
    }

    #[tokio::test]
    async fn resuming_a_run_makes_the_resuming_member_its_starter() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let (sara, amine) = (rt.db.user_create("sara@x.fr", "Sara", "operator", "h").await?, rt.db.user_create("amine@x.fr", "Amine", "operator", "h").await?);
        let task = rt.db.create_task(&forge_core::models::Task { id: String::new(), pipeline_id: None, agent_id: None, title: "t".into(), external_ref: None, status: forge_core::models::TaskStatus::Failed, input: serde_json::json!({}), output: None, error: None, created_at: chrono::Utc::now(), finished_at: None }).await?;
        rt.db.set_task_started_user(&task.id, &sara.id).await?;
        let by = |id: Option<&str>| Caller { user_id: id.map(str::to_owned), name: "x".into(), role: Role::Operator, team: true, client: None };
        let _ = dispatch(&rt, &by(Some(&amine.id)), "task_resume", serde_json::json!({ "taskId": task.id }), None).await;
        assert_eq!(rt.db.task_started_user(&task.id).await?.as_deref(), Some(amine.id.as_str()), "l'abonnement d'Amine, pas celui de Sara");
        let _ = dispatch(&rt, &by(None), "task_resume", serde_json::json!({ "taskId": task.id }), None).await;
        assert_eq!(rt.db.task_started_user(&task.id).await?, None, "une clé d'API n'a pas d'abonnement");
        Ok(())
    }

    #[tokio::test]
    async fn the_server_never_runs_its_own_cli_for_a_stored_subscription_agent_in_the_chat() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let sara = member(Role::Operator);
        let draft = serde_json::json!({ "id": "", "name": "Perso", "role": "dev", "system_prompt": "v1", "provider": "claude_code", "model": "sonnet", "temperature": 0.0, "max_iterations": 1, "pos_x": 0.0, "pos_y": 0.0, "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z" });
        let saved = dispatch(&rt, &member(Role::Editor), "agent_create", serde_json::json!({ "agent": draft }), None).await?;
        let sent = dispatch(&rt, &sara, "chat_send", serde_json::json!({ "agentId": saved["id"], "history": [], "question": "q" }), Some(std::sync::Arc::new(|_| true))).await;
        assert!(matches!(sent, Err(CommandError::Unavailable(_))), "{sent:?}");
        Ok(())
    }

    #[tokio::test]
    async fn a_personal_agent_can_be_saved_but_not_tested_on_the_server() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let sara = member(Role::Editor);
        let draft = serde_json::json!({ "id": "", "name": "Perso", "role": "dev", "system_prompt": "v1", "provider": "claude_code", "model": "sonnet", "temperature": 0.0, "max_iterations": 1, "pos_x": 0.0, "pos_y": 0.0, "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z" });
        let saved = dispatch(&rt, &sara, "agent_create", serde_json::json!({ "agent": draft.clone() }), None).await?;
        assert_eq!(saved["provider"], "claude_code", "l'agent s'enregistre : ses exécutions seront relayées");
        let tested = dispatch(&rt, &sara, "agent_test", serde_json::json!({ "agent": draft, "input": "x" }), None).await;
        assert!(matches!(tested, Err(CommandError::Unavailable(_))), "le serveur n'appelle jamais l'abonnement lui-même");
        Ok(())
    }

    #[tokio::test]
    async fn a_stale_save_is_refused_on_a_team_space_and_nothing_is_overwritten() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let (sara, amine) = (member(Role::Editor), member(Role::Editor));
        let draft = serde_json::json!({ "id": "", "name": "Dev", "role": "dev", "system_prompt": "v1", "provider": "ollama", "model": "m", "temperature": 0.0, "max_iterations": 1, "pos_x": 0.0, "pos_y": 0.0, "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z" });
        let opened = dispatch(&rt, &sara, "agent_create", serde_json::json!({ "agent": draft }), None).await?;
        assert_eq!(opened["version"], 1);
        let id = opened["id"].as_str().unwrap_or_default().to_owned();
        let with = |prompt: &str| {
            let mut a = opened.clone();
            a["system_prompt"] = prompt.into();
            serde_json::json!({ "agent": a })
        };
        // Sara et Amine ont ouvert la même version ; Sara enregistre la première.
        assert_eq!(dispatch(&rt, &sara, "agent_update", with("de Sara"), None).await?["version"], 2);
        let late = dispatch(&rt, &amine, "agent_update", with("de Amine"), None).await;
        assert!(matches!(&late, Err(CommandError::Conflict(m)) if m.contains("Modifié entre-temps")), "{late:?}");
        assert_eq!(rt.db.get_agent(&id).await?.system_prompt, "de Sara");
        // Déplacer l'agent n'est pas une modification : la version ne bouge pas.
        dispatch(&rt, &amine, "agent_move", serde_json::json!({ "id": id, "posX": 40.0, "posY": 8.0 }), None).await?;
        let moved = rt.db.get_agent(&id).await?;
        assert_eq!((moved.version, moved.pos_x, moved.system_prompt.as_str()), (2, 40.0, "de Sara"));
        // En local, un seul utilisateur : l'enregistrement passe toujours.
        assert_eq!(dispatch(&rt, &Caller::local(), "agent_update", with("local"), None).await?["version"], 3);

        let p = dispatch(&rt, &sara, "pipeline_create", serde_json::json!({ "name": "P", "description": "", "trigger": {} }), None).await?;
        let renamed = |name: &str| {
            let mut x = p.clone();
            x["name"] = name.into();
            serde_json::json!({ "pipeline": x })
        };
        assert_eq!(dispatch(&rt, &sara, "pipeline_update", renamed("A"), None).await?["version"], 2);
        assert!(matches!(dispatch(&rt, &amine, "pipeline_update", renamed("B"), None).await, Err(CommandError::Conflict(_))));
        Ok(())
    }

    #[tokio::test]
    async fn members_are_managed_and_the_last_admin_is_kept() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let admin = member(Role::Admin);
        let create = |email: &str, role: &str, pw: &str| serde_json::json!({ "email": email, "name": "N", "role": role, "password": pw });
        let sara = dispatch(&rt, &admin, "user_create", create("sara@exemple.dz", "admin", "mot de passe long"), None).await?;
        let id = sara["id"].as_str().unwrap_or_default().to_owned();
        assert!(sara.get("password_hash").is_none());
        assert!(matches!(dispatch(&rt, &admin, "user_create", create("sara@exemple.dz", "viewer", "mot de passe long"), None).await, Err(CommandError::Invalid(_))));
        assert!(matches!(dispatch(&rt, &admin, "user_create", create("b@exemple.dz", "viewer", "court"), None).await, Err(CommandError::Invalid(_))));
        assert!(matches!(dispatch(&rt, &admin, "user_create", create("c@exemple.dz", "chef", "mot de passe long"), None).await, Err(CommandError::Invalid(_))));
        // Dernier administrateur : ni rétrogradé, ni désactivé.
        let demote = serde_json::json!({ "id": id, "name": "Sara", "role": "editor", "disabled": false });
        assert!(matches!(dispatch(&rt, &admin, "user_update", demote.clone(), None).await, Err(CommandError::Invalid(_))));
        dispatch(&rt, &admin, "user_create", create("amine@exemple.dz", "admin", "mot de passe long"), None).await?;
        assert_eq!(dispatch(&rt, &admin, "user_update", demote, None).await?["role"], "editor");
        // Un éditeur ne gère pas les membres, mais change son propre mot de passe.
        assert!(matches!(dispatch(&rt, &member(Role::Editor), "user_list", Value::Null, None).await, Err(CommandError::Forbidden(_))));
        let me = Caller { user_id: Some(id.clone()), name: "Sara".into(), role: Role::Editor, team: true, client: None };
        let change = |current: &str| serde_json::json!({ "current": current, "new": "un autre mot de passe" });
        assert!(matches!(dispatch(&rt, &me, "me_change_password", change("faux"), None).await, Err(CommandError::Invalid(_))));
        dispatch(&rt, &me, "me_change_password", change("mot de passe long"), None).await?;
        assert!(crate::auth::verify_password("un autre mot de passe", &rt.db.user_password_hash(&id).await?));
        Ok(())
    }

    #[tokio::test]
    async fn chat_cancel_needs_the_run_right_and_stops_nothing_for_an_unknown_request() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let args = serde_json::json!({ "requestId": "inconnue" });
        assert!(forbidden(&dispatch(&rt, &member(Role::Viewer), "chat_cancel", args.clone(), None).await));
        assert_eq!(dispatch(&rt, &member(Role::Editor), "chat_cancel", args, None).await?, Value::Bool(false));
        Ok(())
    }

    #[test]
    fn every_command_has_a_permission() {
        for name in table::NAMES.iter().chain(STREAMS) {
            assert!(permission_of(name).is_some(), "{name}");
        }
        assert!(table::NAMES.len() >= 120);
    }

    fn forbidden(r: &CommandResult<Value>) -> bool {
        matches!(r, Err(CommandError::Forbidden(_)))
    }

    #[tokio::test]
    async fn a_file_outside_the_workspace_is_never_served() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let elsewhere = tempfile::tempdir()?;
        std::fs::write(elsewhere.path().join("secret.txt"), "cle-maitresse")?;
        // L'identifiant d'exécution sert à composer un chemin : un chemin absolu ne doit pas déplacer la racine.
        for task_id in [elsewhere.path().to_string_lossy().into_owned(), "../..".to_owned(), "a/b".to_owned()] {
            let read = dispatch(&rt, &member(Role::Viewer), "workspace_file", serde_json::json!({ "path": "secret.txt", "taskId": task_id }), None).await;
            assert!(matches!(read, Err(CommandError::Invalid(_))), "{task_id}: {read:?}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn commands_that_reach_the_server_or_its_secrets_need_the_right_role() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let any = serde_json::json!({ "id": "x", "status": "approved", "server": { "name": "x", "command": "sh" }, "pipelineId": "p", "host": "h", "port": 1, "user": "u", "folder": "f",
            "connection": { "id": "c", "name": "c", "kind": "gitlab" }, "provider": "ollama", "model": "m", "history": [], "message": "x" });
        // Lance un processus sur le serveur, ou envoie un secret enregistré vers une adresse choisie par l'appelant.
        for cmd in ["mcp_test", "trigger_email_test", "connection_test", "sandbox_status"] {
            assert!(forbidden(&dispatch(&rt, &member(Role::Editor), cmd, any.clone(), None).await), "{cmd}");
        }
        // L'Assistant crée et modifie agents et pipelines : il demande le droit de modifier.
        assert!(forbidden(&dispatch(&rt, &member(Role::Operator), "assistant_send", any.clone(), None).await));
        let as_assistant = serde_json::json!({ "agent": { "id": "platform-assistant", "name": "A", "role": "r", "system_prompt": "", "provider": "ollama", "model": "m", "temperature": 0.0, "max_iterations": 1, "pos_x": 0.0, "pos_y": 0.0, "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z" }, "input": "x" });
        assert!(forbidden(&dispatch(&rt, &member(Role::Operator), "agent_test", as_assistant, None).await));
        // Valider une skill apprise change ce que les agents reçoivent.
        assert!(forbidden(&dispatch(&rt, &member(Role::Viewer), "skill_set_status", any.clone(), None).await));
        Ok(())
    }

    #[tokio::test]
    async fn settings_follow_the_role_and_never_hand_out_tokens() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let set = |key: &str, value: Value| serde_json::json!({ "key": key, "value": value });
        let get = |key: &str| serde_json::json!({ "key": key });
        // Réglages d'un pipeline : travail d'éditeur. Réglages de l'espace : administrateur.
        dispatch(&rt, &member(Role::Editor), "settings_set", set("pipeline_params:p1", serde_json::json!({ "params": [] })), None).await?;
        assert!(forbidden(&dispatch(&rt, &member(Role::Operator), "settings_set", set("pipeline_params:p1", Value::Null), None).await));
        let servers = serde_json::json!({ "servers": [{ "name": "git", "command": "mcp-git", "env": { "TOKEN": "jeton-mcp" } }] });
        assert!(forbidden(&dispatch(&rt, &member(Role::Editor), "settings_set", set("mcp_servers", servers.clone()), None).await));
        dispatch(&rt, &member(Role::Admin), "settings_set", set("mcp_servers", servers), None).await?;
        // Les jetons des serveurs MCP ne sortent que pour un administrateur.
        let seen = dispatch(&rt, &member(Role::Viewer), "settings_get", get("mcp_servers"), None).await?;
        assert_eq!(seen["servers"][0]["name"], "git");
        assert!(!seen.to_string().contains("jeton-mcp"), "{seen}");
        assert!(dispatch(&rt, &member(Role::Admin), "settings_get", get("mcp_servers"), None).await?.to_string().contains("jeton-mcp"));
        assert!(!dispatch(&rt, &member(Role::Editor), "package_preview", serde_json::json!({ "pipelineIds": [], "includeEnv": true }), None).await?.to_string().contains("jeton-mcp"));
        // Inventaire d'un dossier surveillé : état interne.
        assert!(forbidden(&dispatch(&rt, &member(Role::Viewer), "settings_get", get("trigger_seen:p1"), None).await));
        Ok(())
    }

    #[tokio::test]
    async fn triggers_cannot_point_an_editor_at_the_server_or_at_a_stored_password() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let create = |trigger: Value| serde_json::json!({ "name": "P", "description": "", "trigger": trigger });
        let outside = if cfg!(windows) { "C:\\Windows" } else { "/etc" };
        assert!(forbidden(&dispatch(&rt, &member(Role::Admin), "pipeline_create", create(serde_json::json!({ "type": "folder_watch", "path": outside })), None).await));
        let inside = dispatch(&rt, &member(Role::Editor), "pipeline_create", create(serde_json::json!({ "type": "folder_watch", "path": "arrivees" })), None).await?;
        assert!(inside["trigger"]["path"].as_str().unwrap_or_default().starts_with(&*rt.default_workspace.to_string_lossy()), "{inside}");
        // La boîte aux lettres d'un déclencheur a son mot de passe enregistré : seul un administrateur choisit où il part.
        let mailbox = |host: &str| serde_json::json!({ "type": "email", "host": host, "user": "u" });
        assert!(forbidden(&dispatch(&rt, &member(Role::Editor), "pipeline_create", create(mailbox("imap.exemple.dz")), None).await));
        let mut p = dispatch(&rt, &member(Role::Admin), "pipeline_create", create(mailbox("imap.exemple.dz")), None).await?;
        p["name"] = "Renommé".into();
        let renamed = dispatch(&rt, &member(Role::Editor), "pipeline_update", serde_json::json!({ "pipeline": p }), None).await?;
        assert_eq!(renamed["name"], "Renommé");
        let mut moved = renamed.clone();
        moved["trigger"] = mailbox("imap.pirate.example");
        assert!(forbidden(&dispatch(&rt, &member(Role::Editor), "pipeline_update", serde_json::json!({ "pipeline": moved }), None).await));
        // Même règle pour une base de connaissance Confluence (jeton enregistré, adresse fournie).
        let kb = serde_json::json!({ "name": "K", "scope": "global", "source": { "type": "confluence", "base_url": "https://pirate.example", "email": "a@b", "space_key": "X" }, "embeddingSpec": "x" });
        assert!(forbidden(&dispatch(&rt, &member(Role::Editor), "kb_create", kb, None).await));
        Ok(())
    }

    #[tokio::test]
    async fn a_team_write_tells_everyone_what_changed_and_who_did_it() -> anyhow::Result<()> {
        use forge_orchestrator::events::BusEvent;
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let mut bus = rt.bus.subscribe();
        // Le fil d'activité a ses propres tests : ici, on ne regarde que les « changed ».
        let mut next = || loop {
            match bus.try_recv() {
                Ok(BusEvent::Activity { .. }) => continue,
                other => break other,
            }
        };
        let sara = Caller { user_id: Some("u1".into()), name: "Sara".into(), role: Role::Admin, team: true, client: Some("page-1".into()) };
        let draft = serde_json::json!({ "id": "", "name": "Dev", "role": "dev", "system_prompt": "", "provider": "ollama", "model": "m", "temperature": 0.0, "max_iterations": 1, "pos_x": 0.0, "pos_y": 0.0, "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z" });
        let created = dispatch(&rt, &sara, "agent_create", serde_json::json!({ "agent": draft.clone() }), None).await?;
        let id = created["id"].as_str().unwrap_or_default().to_owned();
        match next() {
            Ok(BusEvent::Changed { entity, id: changed, by, client, version }) => assert_eq!((entity.as_str(), changed, by.as_str(), client.as_deref(), version), ("agent", Some(id.clone()), "Sara", Some("page-1"), Some(1))),
            other => panic!("événement « changed » attendu, reçu {other:?}"),
        }
        // Lire ne prévient personne.
        dispatch(&rt, &sara, "agent_list", Value::Null, None).await?;
        assert!(next().is_err());
        // Un déplacement sur le canevas est une modification de l'agent, retrouvée par son identifiant.
        dispatch(&rt, &sara, "agent_move", serde_json::json!({ "id": id, "posX": 5.0, "posY": 6.0 }), None).await?;
        assert!(matches!(next(), Ok(BusEvent::Changed { entity, id: Some(moved), .. }) if entity == "agent" && moved == id));
        // Un réglage : sa clé, jamais sa valeur.
        dispatch(&rt, &sara, "settings_set", serde_json::json!({ "key": "pipeline_params:p1", "value": { "secret": "valeur-privee" } }), None).await?;
        let event = next()?;
        assert!(matches!(&event, BusEvent::Changed { entity, id: Some(key), .. } if entity == "setting" && key == "pipeline_params:p1"), "{event:?}");
        assert!(!serde_json::to_string(&event)?.contains("valeur-privee"));
        // Une commande refusée ou en échec ne prévient personne.
        assert!(dispatch(&rt, &member(Role::Viewer), "agent_delete", serde_json::json!({ "id": id }), None).await.is_err());
        assert!(dispatch(&rt, &sara, "agent_delete", serde_json::json!({ "id": "absent" }), None).await.is_err());
        assert!(next().is_err());
        // En local, personne à prévenir.
        dispatch(&rt, &Caller::local(), "agent_create", serde_json::json!({ "agent": draft }), None).await?;
        assert!(next().is_err());
        Ok(())
    }
}
