use chrono::Utc;
use forge_core::models::Agent;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

fn from_row(r: &SqliteRow) -> DbResult<Agent> {
    Ok(Agent {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        role: r.try_get("role")?,
        system_prompt: r.try_get("system_prompt")?,
        provider: r.try_get::<String, _>("provider")?.parse()?,
        model: r.try_get("model")?,
        temperature: r.try_get("temperature")?,
        max_iterations: r.try_get("max_iterations")?,
        pos_x: r.try_get("pos_x")?,
        pos_y: r.try_get("pos_y")?,
        created_at: r.try_get("created_at")?,
        updated_at: r.try_get("updated_at")?,
        version: r.try_get("version")?,
    })
}

impl Db {
    /// Crée un agent ; `id`, `created_at` et `updated_at` sont (re)générés.
    pub async fn create_agent(&self, a: &Agent) -> DbResult<Agent> {
        let id = new_id();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO agents (id, name, role, system_prompt, provider, model, temperature, \
             max_iterations, pos_x, pos_y, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&a.name)
        .bind(&a.role)
        .bind(&a.system_prompt)
        .bind(a.provider.as_str())
        .bind(&a.model)
        .bind(a.temperature)
        .bind(a.max_iterations)
        .bind(a.pos_x)
        .bind(a.pos_y)
        .bind(now)
        .bind(now)
        .execute(self.pool())
        .await?;
        self.get_agent(&id).await
    }

    pub async fn get_agent(&self, id: &str) -> DbResult<Agent> {
        let row = sqlx::query("SELECT * FROM agents WHERE id = ?")
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or_else(|| DbError::NotFound { entity: "agent", id: id.to_owned() })?;
        from_row(&row)
    }

    pub async fn list_agents(&self) -> DbResult<Vec<Agent>> {
        sqlx::query("SELECT * FROM agents ORDER BY created_at")
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }

    /// Enregistre l'agent sans condition (usage interne, mode local). La version augmente.
    pub async fn update_agent(&self, a: &Agent) -> DbResult<Agent> {
        self.write_agent(a, false).await
    }

    /// Enregistre l'agent seulement si `a.version` est encore la version en base : sinon `Conflict`, rien n'est écrit.
    pub async fn update_agent_checked(&self, a: &Agent) -> DbResult<Agent> {
        self.write_agent(a, true).await
    }

    /// Déplace l'agent sur le canevas. Ce n'est pas une modification de l'agent : sa version ne change pas.
    pub async fn move_agent(&self, id: &str, pos_x: f64, pos_y: f64) -> DbResult<()> {
        let res = sqlx::query("UPDATE agents SET pos_x = ?, pos_y = ? WHERE id = ?").bind(pos_x).bind(pos_y).bind(id).execute(self.pool()).await?;
        if res.rows_affected() == 0 {
            return Err(DbError::NotFound { entity: "agent", id: id.to_owned() });
        }
        Ok(())
    }

    async fn write_agent(&self, a: &Agent, checked: bool) -> DbResult<Agent> {
        let res = sqlx::query(
            "UPDATE agents SET name = ?, role = ?, system_prompt = ?, provider = ?, model = ?, \
             temperature = ?, max_iterations = ?, pos_x = ?, pos_y = ?, updated_at = ?, version = version + 1 WHERE id = ? AND (? OR version = ?)",
        )
        .bind(&a.name)
        .bind(&a.role)
        .bind(&a.system_prompt)
        .bind(a.provider.as_str())
        .bind(&a.model)
        .bind(a.temperature)
        .bind(a.max_iterations)
        .bind(a.pos_x)
        .bind(a.pos_y)
        .bind(Utc::now())
        .bind(&a.id)
        .bind(!checked)
        .bind(a.version)
        .execute(self.pool())
        .await?;
        if res.rows_affected() == 0 {
            // Absent, ou présent à une autre version.
            self.get_agent(&a.id).await?;
            return Err(DbError::Conflict { entity: "agent", id: a.id.clone() });
        }
        self.get_agent(&a.id).await
    }

    pub async fn delete_agent(&self, id: &str) -> DbResult<()> {
        let res = sqlx::query("DELETE FROM agents WHERE id = ?")
            .bind(id)
            .execute(self.pool())
            .await?;
        if res.rows_affected() == 0 {
            return Err(DbError::NotFound { entity: "agent", id: id.to_owned() });
        }
        Ok(())
    }
}
