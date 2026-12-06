//! Mémoire partagée d'un pipeline : notes communes à tous ses agents, écrites par eux ou à la main.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineMemory {
    pub id: String,
    pub pipeline_id: String,
    pub content: String,
    /// Nom de l'agent auteur, ou « Vous ».
    pub author: String,
    /// Exécution d'origine, pour une note écrite par un agent.
    pub task_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Notes conservées par pipeline : au-delà, les plus anciennes sont oubliées.
pub const MAX_NOTES: i64 = 200;

fn from_row(r: &SqliteRow) -> DbResult<PipelineMemory> {
    Ok(PipelineMemory {
        id: r.try_get("id")?,
        pipeline_id: r.try_get("pipeline_id")?,
        content: r.try_get("content")?,
        author: r.try_get("author")?,
        task_id: r.try_get("task_id")?,
        created_at: r.try_get("created_at")?,
    })
}

impl Db {
    /// Notes du pipeline, de la plus ancienne à la plus récente.
    pub async fn list_pipeline_memories(&self, pipeline_id: &str) -> DbResult<Vec<PipelineMemory>> {
        sqlx::query("SELECT * FROM pipeline_memories WHERE pipeline_id = ? ORDER BY created_at, rowid")
            .bind(pipeline_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }

    /// Ajoute une note. Une note identique à une note existante n'est pas dupliquée : l'existante est rendue.
    pub async fn add_pipeline_memory(&self, pipeline_id: &str, content: &str, author: &str, task_id: Option<&str>) -> DbResult<PipelineMemory> {
        let content = content.trim();
        if let Some(row) = sqlx::query("SELECT * FROM pipeline_memories WHERE pipeline_id = ? AND content = ?").bind(pipeline_id).bind(content).fetch_optional(self.pool()).await? {
            return from_row(&row);
        }
        let id = new_id();
        sqlx::query("INSERT INTO pipeline_memories (id, pipeline_id, content, author, task_id, created_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(pipeline_id)
            .bind(content)
            .bind(author)
            .bind(task_id)
            .bind(Utc::now())
            .execute(self.pool())
            .await?;
        sqlx::query(
            "DELETE FROM pipeline_memories WHERE pipeline_id = ? AND id NOT IN \
             (SELECT id FROM pipeline_memories WHERE pipeline_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?)",
        )
        .bind(pipeline_id)
        .bind(pipeline_id)
        .bind(MAX_NOTES)
        .execute(self.pool())
        .await?;
        let row = sqlx::query("SELECT * FROM pipeline_memories WHERE id = ?").bind(&id).fetch_one(self.pool()).await?;
        from_row(&row)
    }

    pub async fn update_pipeline_memory(&self, id: &str, content: &str) -> DbResult<()> {
        sqlx::query("UPDATE pipeline_memories SET content = ? WHERE id = ?").bind(content.trim()).bind(id).execute(self.pool()).await?;
        Ok(())
    }

    pub async fn delete_pipeline_memory(&self, id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM pipeline_memories WHERE id = ?").bind(id).execute(self.pool()).await?;
        Ok(())
    }

    /// Efface toute la mémoire partagée du pipeline ; rend le nombre de notes effacées.
    pub async fn clear_pipeline_memories(&self, pipeline_id: &str) -> DbResult<u64> {
        Ok(sqlx::query("DELETE FROM pipeline_memories WHERE pipeline_id = ?").bind(pipeline_id).execute(self.pool()).await?.rows_affected())
    }
}
