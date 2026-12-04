//! Les secrets sont écrits depuis l'UI mais ne sont jamais relus par elle :
//! seul le backend les lit (pour appeler les LLM / connecteurs).

use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub async fn secret_set(state: State<'_, AppState>, key: String, value: String) -> CommandResult<()> {
    Ok(state.secrets.set(&key, &value).await?)
}

#[tauri::command]
pub async fn secret_exists(state: State<'_, AppState>, key: String) -> CommandResult<bool> {
    Ok(state.secrets.exists(&key).await?)
}

#[tauri::command]
pub async fn secret_delete(state: State<'_, AppState>, key: String) -> CommandResult<()> {
    Ok(state.secrets.delete(&key).await?)
}
