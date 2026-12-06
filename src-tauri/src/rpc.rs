//! Les commandes de l'application passent par le répartiteur commun avec le serveur d'équipe.

use std::sync::Arc;

use forge_runtime::commands::{dispatch, Caller};
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub async fn rpc(state: State<'_, AppState>, cmd: String, args: Option<Value>) -> CommandResult<Value> {
    dispatch(&state, &Caller::local(), &cmd, args.unwrap_or(Value::Null), None).await
}

/// Commande qui émet des événements pendant son exécution (indexation, chat) : ils arrivent sur `on_event`.
#[tauri::command]
pub async fn rpc_stream(state: State<'_, AppState>, cmd: String, args: Option<Value>, on_event: Channel<Value>) -> CommandResult<Value> {
    let sink: forge_runtime::commands::Sink = Arc::new(move |v| on_event.send(v).is_ok());
    dispatch(&state, &Caller::local(), &cmd, args.unwrap_or(Value::Null), Some(sink)).await
}
