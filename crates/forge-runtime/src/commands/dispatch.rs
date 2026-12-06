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

/// Ce qu'un espace d'équipe interdit ou réécrit avant d'exécuter une commande.
fn team_rules(rt: &Runtime, cmd: &str, args: &mut Value) -> CommandResult<()> {
    if LOCAL_ONLY.contains(&cmd) {
        return Err(CommandError::Unavailable("cette action n'existe que dans l'application en mode local".into()));
    }
    if matches!(cmd, "secret_set" | "secret_delete") && !rt.secrets.is_encrypted_file() {
        return Err(CommandError::Unavailable("le serveur n'accepte pas de secrets depuis l'interface : démarrez-le avec AGENTFORGE_MASTER_KEY".into()));
    }
    let provider = |v: &Value| v.get("provider").and_then(Value::as_str) == Some(PERSONAL_PROVIDER);
    if provider(args) || args.get("agent").is_some_and(provider) {
        return Err(CommandError::Unavailable("« Claude Code (abonnement) » n'est pas disponible sur un espace d'équipe : choisissez un fournisseur avec une clé d'API".into()));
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
    if STREAMS.contains(&cmd) {
        return Some(Permission::Run);
    }
    if cmd == "me_change_password" {
        return Some(Permission::Read);
    }
    table::table_permission(cmd)
}

/// Exécute une commande pour `caller`. `sink` reçoit les événements des commandes en flux.
pub async fn dispatch(rt: &Runtime, caller: &Caller, cmd: &str, mut args: Value, sink: Option<Sink>) -> CommandResult<Value> {
    let Some(needed) = permission_of(cmd) else { return Err(CommandError::Unknown(cmd.to_owned())) };
    if !caller.allows(needed) {
        return Err(CommandError::Forbidden(format!("votre rôle ({}) ne permet pas cette action", caller.role.as_str())));
    }
    if caller.team {
        team_rules(rt, cmd, &mut args)?;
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
        "pipeline_update" if caller.team => {
            #[derive(serde::Deserialize)]
            struct Args {
                pipeline: forge_core::models::Pipeline,
            }
            let a: Args = parse(cmd, args)?;
            out(super::pipelines::pipeline_update_checked(rt, a.pipeline).await?)
        }
        "pipeline_run" if caller.team => {
            let task = Box::pin(table::run(rt, cmd, args)).await?;
            if let Some(id) = task.get("id").and_then(Value::as_str) {
                rt.db.set_task_started_by(id, &caller.name).await?;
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
            }
            let a: Args = parse(cmd, args)?;
            out(knowledge::chat_send(rt, a.agent_id, a.history, a.question, a.files, a.wide, sink()).await?)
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
        let viewer = Caller { user_id: Some("u".into()), name: "V".into(), role: Role::Viewer, team: true };
        assert!(dispatch(&rt, &viewer, "agent_list", Value::Null, None).await.is_ok());
        assert!(matches!(dispatch(&rt, &viewer, "agent_delete", serde_json::json!({ "id": "x" }), None).await, Err(CommandError::Forbidden(_))));
        assert!(matches!(dispatch(&rt, &viewer, "pipeline_run", serde_json::json!({}), None).await, Err(CommandError::Forbidden(_))));
        Ok(())
    }

    fn member(role: Role) -> Caller {
        Caller { user_id: Some("u".into()), name: "Membre".into(), role, team: true }
    }

    #[tokio::test]
    async fn each_role_gets_exactly_its_permissions() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        // Une commande par permission : lire, lancer, modifier, administrer.
        let probes = [("agent_list", Permission::Read), ("task_cancel", Permission::Run), ("agent_delete", Permission::Edit), ("settings_set", Permission::Admin)];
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
        let me = Caller { user_id: Some(id.clone()), name: "Sara".into(), role: Role::Editor, team: true };
        let change = |current: &str| serde_json::json!({ "current": current, "new": "un autre mot de passe" });
        assert!(matches!(dispatch(&rt, &me, "me_change_password", change("faux"), None).await, Err(CommandError::Invalid(_))));
        dispatch(&rt, &me, "me_change_password", change("mot de passe long"), None).await?;
        assert!(crate::auth::verify_password("un autre mot de passe", &rt.db.user_password_hash(&id).await?));
        Ok(())
    }

    #[test]
    fn every_command_has_a_permission() {
        for name in table::NAMES.iter().chain(STREAMS) {
            assert!(permission_of(name).is_some(), "{name}");
        }
        assert!(table::NAMES.len() >= 120);
    }
}
