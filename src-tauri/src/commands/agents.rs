use forge_core::models::Agent;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub async fn agent_list(state: State<'_, AppState>) -> CommandResult<Vec<Agent>> {
    Ok(state.db.list_agents().await?)
}

#[tauri::command]
pub async fn agent_get(state: State<'_, AppState>, id: String) -> CommandResult<Agent> {
    Ok(state.db.get_agent(&id).await?)
}

#[tauri::command]
pub async fn agent_create(state: State<'_, AppState>, agent: Agent) -> CommandResult<Agent> {
    Ok(state.db.create_agent(&agent).await?)
}

#[tauri::command]
pub async fn agent_update(state: State<'_, AppState>, agent: Agent) -> CommandResult<Agent> {
    // L'état précédent est conservé dans l'historique des versions.
    crate::commands::lab::snapshot_agent(&state, &agent.id, "").await?;
    Ok(state.db.update_agent(&agent).await?)
}

#[tauri::command]
pub async fn agent_delete(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.db.delete_agent(&id).await?)
}
