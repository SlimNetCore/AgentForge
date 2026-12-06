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
    table::table_permission(cmd)
}

/// Exécute une commande pour `caller`. `sink` reçoit les événements des commandes en flux.
pub async fn dispatch(rt: &Runtime, caller: &Caller, cmd: &str, args: Value, sink: Option<Sink>) -> CommandResult<Value> {
    let Some(needed) = permission_of(cmd) else { return Err(CommandError::Unknown(cmd.to_owned())) };
    if !caller.allows(needed) {
        return Err(CommandError::Forbidden(format!("votre rôle ({}) ne permet pas cette action", caller.role.as_str())));
    }
    let sink = || sink.clone().unwrap_or_else(|| Arc::new(|_| true));
    match cmd {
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

    #[test]
    fn every_command_has_a_permission() {
        for name in table::NAMES.iter().chain(STREAMS) {
            assert!(permission_of(name).is_some(), "{name}");
        }
        assert!(table::NAMES.len() >= 120);
    }
}
