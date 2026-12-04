use forge_core::models::AgentStep;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{Db, DbResult};

fn from_row(r: &SqliteRow) -> DbResult<AgentStep> {
    Ok(AgentStep {
        id: r.try_get("id")?,
        task_id: r.try_get("task_id")?,
        agent_id: r.try_get("agent_id")?,
        seq: r.try_get("seq")?,
        kind: r.try_get("kind")?,
        name: r.try_get("name")?,
        content: r.try_get("content")?,
        is_error: r.try_get::<i64, _>("is_error")? != 0,
        created_at: r.try_get("created_at")?,
    })
}

impl Db {
    pub async fn append_step(&self, s: &AgentStep) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO agent_steps (id, task_id, agent_id, seq, kind, name, content, is_error, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&s.id)
        .bind(&s.task_id)
        .bind(&s.agent_id)
        .bind(s.seq)
        .bind(&s.kind)
        .bind(&s.name)
        .bind(&s.content)
        .bind(i64::from(s.is_error))
        .bind(s.created_at)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn list_steps(&self, task_id: &str) -> DbResult<Vec<AgentStep>> {
        sqlx::query("SELECT * FROM agent_steps WHERE task_id = ? ORDER BY created_at, seq, rowid")
            .bind(task_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }
}

impl Db {
    /// Dernières décisions autonomes des agents (toutes tâches confondues), les plus récentes d'abord.
    pub async fn recent_decisions(&self, limit: i64) -> DbResult<Vec<AgentStep>> {
        sqlx::query("SELECT * FROM agent_steps WHERE kind = 'decision' ORDER BY created_at DESC, rowid DESC LIMIT ?")
            .bind(limit)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }
}
