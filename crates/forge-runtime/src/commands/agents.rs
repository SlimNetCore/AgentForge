use forge_core::models::Agent;

use crate::commands::error::CommandResult;
use crate::Runtime;

pub async fn agent_list(state: &Runtime) -> CommandResult<Vec<Agent>> {
    Ok(state.db.list_agents().await?)
}

pub async fn agent_get(state: &Runtime, id: String) -> CommandResult<Agent> {
    Ok(state.db.get_agent(&id).await?)
}

pub async fn agent_create(state: &Runtime, agent: Agent) -> CommandResult<Agent> {
    Ok(state.db.create_agent(&agent).await?)
}

pub async fn agent_update(state: &Runtime, agent: Agent) -> CommandResult<Agent> {
    // L'état précédent est conservé dans l'historique des versions.
    crate::commands::lab::snapshot_agent(state, &agent.id, "").await?;
    Ok(state.db.update_agent(&agent).await?)
}

pub async fn agent_delete(state: &Runtime, id: String) -> CommandResult<()> {
    Ok(state.db.delete_agent(&id).await?)
}
