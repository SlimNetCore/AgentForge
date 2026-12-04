use chrono::Utc;
use forge_core::models::AgentMessage;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbResult};

fn from_row(r: &SqliteRow) -> DbResult<AgentMessage> {
    Ok(AgentMessage {
        id: r.try_get("id")?,
        task_id: r.try_get("task_id")?,
        from_agent_id: r.try_get("from_agent_id")?,
        to_agent_id: r.try_get("to_agent_id")?,
        kind: r.try_get::<String, _>("kind")?.parse()?,
        summary: r.try_get("summary")?,
        content: r.try_get("content")?,
        created_at: r.try_get("created_at")?,
    })
}

impl Db {
    pub async fn append_message(&self, m: &AgentMessage) -> DbResult<AgentMessage> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO agent_messages (id, task_id, from_agent_id, to_agent_id, kind, summary, \
             content, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&m.task_id)
        .bind(&m.from_agent_id)
        .bind(&m.to_agent_id)
        .bind(m.kind.as_str())
        .bind(&m.summary)
        .bind(&m.content)
        .bind(Utc::now())
        .execute(self.pool())
        .await?;
        let row = sqlx::query("SELECT * FROM agent_messages WHERE id = ?")
            .bind(&id)
            .fetch_one(self.pool())
            .await?;
        from_row(&row)
    }

    pub async fn list_messages(&self, task_id: &str) -> DbResult<Vec<AgentMessage>> {
        sqlx::query("SELECT * FROM agent_messages WHERE task_id = ? ORDER BY created_at, rowid")
            .bind(task_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }
}
