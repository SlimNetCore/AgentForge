use forge_core::models::{Skill, SkillStatus};
use forge_skills::SkillManifest;

use crate::commands::error::CommandResult;
use crate::Runtime;

pub async fn skill_list(state: &Runtime) -> CommandResult<Vec<Skill>> {
    Ok(state.db.list_skills().await?)
}

pub async fn skill_list_for_agent(state: &Runtime, agent_id: String) -> CommandResult<Vec<Skill>> {
    Ok(state.db.skills_for_agent(&agent_id).await?)
}

/// Le contenu doit être un SKILL.md valide ; `name` et `description` en sont extraits.
pub async fn skill_create(state: &Runtime, skill: Skill) -> CommandResult<Skill> {
    let manifest = SkillManifest::parse(&skill.content)?;
    let skill = Skill { name: manifest.name, description: manifest.description, ..skill };
    Ok(state.db.create_skill(&skill).await?)
}

/// Modifie un skill existant : le manifeste est revalidé et nom/description en sont déduits.
pub async fn skill_update(state: &Runtime, id: String, content: String) -> CommandResult<Skill> {
    let manifest = SkillManifest::parse(&content)?;
    crate::commands::lab::snapshot_skill(state, &id, "").await?;
    Ok(state.db.update_skill(&id, &manifest.name, &manifest.description, &content).await?)
}

pub async fn skill_delete(state: &Runtime, id: String) -> CommandResult<()> {
    Ok(state.db.delete_skill(&id).await?)
}

/// Validation humaine d'un skill appris (approuver / rejeter).
pub async fn skill_set_status(state: &Runtime, id: String, status: SkillStatus) -> CommandResult<()> {
    Ok(state.db.set_skill_status(&id, status).await?)
}

pub async fn skill_assign(state: &Runtime, agent_id: String, skill_id: String) -> CommandResult<()> {
    Ok(state.db.assign_skill(&agent_id, &skill_id).await?)
}

pub async fn skill_unassign(state: &Runtime, agent_id: String, skill_id: String) -> CommandResult<()> {
    Ok(state.db.unassign_skill(&agent_id, &skill_id).await?)
}
