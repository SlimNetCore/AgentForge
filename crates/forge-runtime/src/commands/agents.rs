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

/// Comme `agent_update`, mais refuse l'enregistrement si quelqu'un a modifié l'agent depuis la version lue
/// (`agent.version`) : sur un espace d'équipe, personne n'écrase le travail d'un autre sans le savoir.
pub async fn agent_update_checked(state: &Runtime, agent: Agent) -> CommandResult<Agent> {
    if state.db.get_agent(&agent.id).await?.version != agent.version {
        return Err(conflict("cet agent"));
    }
    crate::commands::lab::snapshot_agent(state, &agent.id, "").await?;
    state.db.update_agent_checked(&agent).await.map_err(|e| match e {
        forge_db::DbError::Conflict { .. } => conflict("cet agent"),
        other => other.into(),
    })
}

pub(crate) fn conflict(what: &str) -> crate::commands::error::CommandError {
    crate::commands::error::CommandError::Conflict(format!("Modifié entre-temps par quelqu'un d'autre : {what} a changé depuis que vous l'avez ouvert."))
}

/// Déplace l'agent sur le canevas, sans toucher à son contenu ni à sa version.
pub async fn agent_move(state: &Runtime, id: String, pos_x: f64, pos_y: f64) -> CommandResult<()> {
    Ok(state.db.move_agent(&id, pos_x, pos_y).await?)
}

pub async fn agent_delete(state: &Runtime, id: String) -> CommandResult<()> {
    Ok(state.db.delete_agent(&id).await?)
}
