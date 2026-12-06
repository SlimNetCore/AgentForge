use chrono::Utc;
use forge_core::models::{Pipeline, PipelineEdge};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

fn pipeline_from_row(r: &SqliteRow) -> DbResult<Pipeline> {
    Ok(Pipeline {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        description: r.try_get("description")?,
        enabled: r.try_get("enabled")?,
        trigger: serde_json::from_str(&r.try_get::<String, _>("trigger")?)?,
        created_at: r.try_get("created_at")?,
        version: r.try_get("version")?,
    })
}

fn edge_from_row(r: &SqliteRow) -> DbResult<PipelineEdge> {
    Ok(PipelineEdge {
        id: r.try_get("id")?,
        pipeline_id: r.try_get("pipeline_id")?,
        from_agent_id: r.try_get("from_agent_id")?,
        to_agent_id: r.try_get("to_agent_id")?,
        kind: r.try_get::<String, _>("kind")?.parse()?,
        max_iterations: r.try_get("max_iterations")?, condition: r.try_get("condition")?,
    })
}

impl Db {
    pub async fn create_pipeline(&self, p: &Pipeline) -> DbResult<Pipeline> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO pipelines (id, name, description, enabled, trigger, created_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&p.name)
        .bind(&p.description)
        .bind(p.enabled)
        .bind(serde_json::to_string(&p.trigger)?)
        .bind(Utc::now())
        .execute(self.pool())
        .await?;
        self.get_pipeline(&id).await
    }

    pub async fn get_pipeline(&self, id: &str) -> DbResult<Pipeline> {
        let row = sqlx::query("SELECT * FROM pipelines WHERE id = ?")
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or_else(|| DbError::NotFound { entity: "pipeline", id: id.to_owned() })?;
        pipeline_from_row(&row)
    }

    pub async fn list_pipelines(&self) -> DbResult<Vec<Pipeline>> {
        sqlx::query("SELECT * FROM pipelines ORDER BY created_at")
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(pipeline_from_row)
            .collect()
    }

    /// Enregistre le pipeline sans condition (usage interne, mode local). La version augmente.
    pub async fn update_pipeline(&self, p: &Pipeline) -> DbResult<Pipeline> {
        self.write_pipeline(p, false).await
    }

    /// Enregistre le pipeline seulement si `p.version` est encore la version en base : sinon `Conflict`.
    pub async fn update_pipeline_checked(&self, p: &Pipeline) -> DbResult<Pipeline> {
        self.write_pipeline(p, true).await
    }

    async fn write_pipeline(&self, p: &Pipeline, checked: bool) -> DbResult<Pipeline> {
        let res = sqlx::query("UPDATE pipelines SET name = ?, description = ?, enabled = ?, trigger = ?, version = version + 1 WHERE id = ? AND (? OR version = ?)")
            .bind(&p.name)
            .bind(&p.description)
            .bind(p.enabled)
            .bind(serde_json::to_string(&p.trigger)?)
            .bind(&p.id)
            .bind(!checked)
            .bind(p.version)
            .execute(self.pool())
            .await?;
        if res.rows_affected() == 0 {
            self.get_pipeline(&p.id).await?;
            return Err(DbError::Conflict { entity: "pipeline", id: p.id.clone() });
        }
        self.get_pipeline(&p.id).await
    }

    pub async fn delete_pipeline(&self, id: &str) -> DbResult<()> {
        let res = sqlx::query("DELETE FROM pipelines WHERE id = ?")
            .bind(id)
            .execute(self.pool())
            .await?;
        if res.rows_affected() == 0 {
            return Err(DbError::NotFound { entity: "pipeline", id: id.to_owned() });
        }
        Ok(())
    }

    pub async fn add_edge(&self, e: &PipelineEdge) -> DbResult<PipelineEdge> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO pipeline_edges (id, pipeline_id, from_agent_id, to_agent_id, kind, \
             max_iterations, condition) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&e.pipeline_id)
        .bind(&e.from_agent_id)
        .bind(&e.to_agent_id)
        .bind(e.kind.as_str())
        .bind(e.max_iterations)
        .bind(e.condition.as_deref().map(str::trim).filter(|c| !c.is_empty()))
        .execute(self.pool())
        .await?;
        let row = sqlx::query("SELECT * FROM pipeline_edges WHERE id = ?")
            .bind(&id)
            .fetch_one(self.pool())
            .await?;
        edge_from_row(&row)
    }

    pub async fn list_edges(&self, pipeline_id: &str) -> DbResult<Vec<PipelineEdge>> {
        sqlx::query("SELECT * FROM pipeline_edges WHERE pipeline_id = ? ORDER BY rowid")
            .bind(pipeline_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(edge_from_row)
            .collect()
    }

    pub async fn add_pipeline_agent(&self, pipeline_id: &str, agent_id: &str) -> DbResult<()> {
        sqlx::query("INSERT OR IGNORE INTO pipeline_agents (pipeline_id, agent_id) VALUES (?, ?)")
            .bind(pipeline_id)
            .bind(agent_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn remove_pipeline_agent(&self, pipeline_id: &str, agent_id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM pipeline_agents WHERE pipeline_id = ? AND agent_id = ?")
            .bind(pipeline_id)
            .bind(agent_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn list_pipeline_agents(&self, pipeline_id: &str) -> DbResult<Vec<String>> {
        sqlx::query("SELECT agent_id FROM pipeline_agents WHERE pipeline_id = ? ORDER BY rowid")
            .bind(pipeline_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(|r| r.try_get("agent_id").map_err(Into::into))
            .collect()
    }

    pub async fn delete_edge(&self, id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM pipeline_edges WHERE id = ?")
            .bind(id)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}
