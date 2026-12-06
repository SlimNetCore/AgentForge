
use crate::commands::error::CommandResult;
use crate::Runtime;

/// Vérifie que la base répond ; renvoie le nombre d'agents.
pub async fn health(state: &Runtime) -> CommandResult<usize> {
    Ok(state.db.list_agents().await?.len())
}
