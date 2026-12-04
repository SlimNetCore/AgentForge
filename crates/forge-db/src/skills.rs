use chrono::Utc;
use forge_core::models::{Skill, SkillStatus};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

fn from_row(r: &SqliteRow) -> DbResult<Skill> {
    Ok(Skill {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        description: r.try_get("description")?,
        content: r.try_get("content")?,
        origin: r.try_get::<String, _>("origin")?.parse()?,
        status: r.try_get::<String, _>("status")?.parse()?,
        agent_id: r.try_get("agent_id")?,
        created_at: r.try_get("created_at")?,
    })
}

impl Db {
    pub async fn create_skill(&self, s: &Skill) -> DbResult<Skill> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO skills (id, name, description, content, origin, status, agent_id, \
             created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&s.name)
        .bind(&s.description)
        .bind(&s.content)
        .bind(s.origin.as_str())
        .bind(s.status.as_str())
        .bind(&s.agent_id)
        .bind(Utc::now())
        .execute(self.pool())
        .await?;
        self.get_skill(&id).await
    }

    /// Met à jour le contenu d'un skill (nom et description sont dérivés du manifeste par l'appelant).
    pub async fn update_skill(&self, id: &str, name: &str, description: &str, content: &str) -> DbResult<Skill> {
        sqlx::query("UPDATE skills SET name = ?, description = ?, content = ? WHERE id = ?")
            .bind(name)
            .bind(description)
            .bind(content)
            .bind(id)
            .execute(self.pool())
            .await?;
        self.get_skill(id).await
    }

    pub async fn get_skill(&self, id: &str) -> DbResult<Skill> {
        let row = sqlx::query("SELECT * FROM skills WHERE id = ?")
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or_else(|| DbError::NotFound { entity: "skill", id: id.to_owned() })?;
        from_row(&row)
    }

    pub async fn list_skills(&self) -> DbResult<Vec<Skill>> {
        sqlx::query("SELECT * FROM skills ORDER BY created_at")
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }

    /// Skills approuvés applicables à un agent : partagés assignés + skills propres.
    pub async fn skills_for_agent(&self, agent_id: &str) -> DbResult<Vec<Skill>> {
        sqlx::query(
            "SELECT s.* FROM skills s \
             WHERE s.status = 'approved' AND (s.agent_id = ?1 OR s.id IN \
               (SELECT skill_id FROM agent_skills WHERE agent_id = ?1)) \
             ORDER BY s.created_at",
        )
        .bind(agent_id)
        .fetch_all(self.pool())
        .await?
        .iter()
        .map(from_row)
        .collect()
    }

    pub async fn set_skill_status(&self, id: &str, status: SkillStatus) -> DbResult<()> {
        let res = sqlx::query("UPDATE skills SET status = ? WHERE id = ?")
            .bind(status.as_str())
            .bind(id)
            .execute(self.pool())
            .await?;
        if res.rows_affected() == 0 {
            return Err(DbError::NotFound { entity: "skill", id: id.to_owned() });
        }
        Ok(())
    }

    pub async fn delete_skill(&self, id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM skills WHERE id = ?")
            .bind(id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn assign_skill(&self, agent_id: &str, skill_id: &str) -> DbResult<()> {
        sqlx::query("INSERT OR IGNORE INTO agent_skills (agent_id, skill_id) VALUES (?, ?)")
            .bind(agent_id)
            .bind(skill_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn unassign_skill(&self, agent_id: &str, skill_id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM agent_skills WHERE agent_id = ? AND skill_id = ?")
            .bind(agent_id)
            .bind(skill_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}
