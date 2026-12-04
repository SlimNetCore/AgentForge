use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

/// Vérifie que la base répond ; renvoie le nombre d'agents.
#[tauri::command]
pub async fn health(state: State<'_, AppState>) -> CommandResult<usize> {
    Ok(state.db.list_agents().await?.len())
}
