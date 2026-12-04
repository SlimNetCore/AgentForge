//! Historique des versions et politique d'outils par agent.

use chrono::Utc;
use forge_core::models::Version;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

/// Nombre de versions conservées par entité.
const MAX_VERSIONS: i64 = 50;

fn from_row(r: &SqliteRow) -> DbResult<Version> {
    Ok(Version {
        id: r.try_get("id")?,
        entity_type: r.try_get("entity_type")?,
        entity_id: r.try_get("entity_id")?,
        label: r.try_get("label")?,
        content: r.try_get("content")?,
        created_at: r.try_get("created_at")?,
    })
}

impl Db {
    /// Enregistre une version ; ignorée si elle est identique à la dernière. Les plus anciennes sont purgées.
    pub async fn add_version(&self, entity_type: &str, entity_id: &str, label: &str, content: &str) -> DbResult<()> {
        let last: Option<String> = sqlx::query(
            "SELECT content FROM versions WHERE entity_type = ? AND entity_id = ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )
        .bind(entity_type)
        .bind(entity_id)
        .fetch_optional(self.pool())
        .await?
        .map(|r| r.try_get("content"))
        .transpose()?;
        if last.as_deref() == Some(content) {
            return Ok(());
        }
        sqlx::query("INSERT INTO versions (id, entity_type, entity_id, label, content, created_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(new_id())
            .bind(entity_type)
            .bind(entity_id)
            .bind(label)
            .bind(content)
            .bind(Utc::now())
            .execute(self.pool())
            .await?;
        sqlx::query(
            "DELETE FROM versions WHERE entity_type = ? AND entity_id = ? AND id NOT IN \
             (SELECT id FROM versions WHERE entity_type = ? AND entity_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?)",
        )
        .bind(entity_type)
        .bind(entity_id)
        .bind(entity_type)
        .bind(entity_id)
        .bind(MAX_VERSIONS)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Versions d'une entité, de la plus récente à la plus ancienne.
    pub async fn list_versions(&self, entity_type: &str, entity_id: &str) -> DbResult<Vec<Version>> {
        sqlx::query("SELECT * FROM versions WHERE entity_type = ? AND entity_id = ? ORDER BY created_at DESC, rowid DESC")
            .bind(entity_type)
            .bind(entity_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }

    pub async fn get_version(&self, id: &str) -> DbResult<Version> {
        let row = sqlx::query("SELECT * FROM versions WHERE id = ?")
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or_else(|| DbError::NotFound { entity: "version", id: id.to_owned() })?;
        from_row(&row)
    }

    /// Outils autorisés pour l'agent ; `None` = aucune restriction.
    pub async fn agent_tools(&self, agent_id: &str) -> DbResult<Option<Vec<String>>> {
        let row = sqlx::query("SELECT tools FROM agent_tool_policies WHERE agent_id = ?")
            .bind(agent_id)
            .fetch_optional(self.pool())
            .await?;
        match row {
            Some(r) => Ok(Some(serde_json::from_str(&r.try_get::<String, _>("tools")?)?)),
            None => Ok(None),
        }
    }

    /// `None` supprime la restriction (tous les outils).
    pub async fn set_agent_tools(&self, agent_id: &str, tools: Option<&[String]>) -> DbResult<()> {
        match tools {
            Some(list) => {
                sqlx::query(
                    "INSERT INTO agent_tool_policies (agent_id, tools) VALUES (?, ?) \
                     ON CONFLICT(agent_id) DO UPDATE SET tools = excluded.tools",
                )
                .bind(agent_id)
                .bind(serde_json::to_string(list)?)
                .execute(self.pool())
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM agent_tool_policies WHERE agent_id = ?").bind(agent_id).execute(self.pool()).await?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- mémoire et statistiques

use forge_core::models::{AgentMemory, AgentStat};

fn stat(stats: &mut std::collections::HashMap<String, AgentStat>, id: String) -> &mut AgentStat {
    stats.entry(id.clone()).or_insert_with(|| AgentStat { agent_id: id, ..AgentStat::default() })
}

fn memory_from_row(r: &SqliteRow) -> DbResult<AgentMemory> {
    Ok(AgentMemory { id: r.try_get("id")?, agent_id: r.try_get("agent_id")?, content: r.try_get("content")?, created_at: r.try_get("created_at")? })
}

impl Db {
    /// Notes de l'agent, de la plus ancienne à la plus récente.
    pub async fn list_memories(&self, agent_id: &str) -> DbResult<Vec<AgentMemory>> {
        sqlx::query("SELECT * FROM agent_memories WHERE agent_id = ? ORDER BY created_at, rowid")
            .bind(agent_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(memory_from_row)
            .collect()
    }

    pub async fn add_memory(&self, agent_id: &str, content: &str) -> DbResult<AgentMemory> {
        let id = new_id();
        sqlx::query("INSERT INTO agent_memories (id, agent_id, content, created_at) VALUES (?, ?, ?, ?)")
            .bind(&id)
            .bind(agent_id)
            .bind(content.trim())
            .bind(Utc::now())
            .execute(self.pool())
            .await?;
        let row = sqlx::query("SELECT * FROM agent_memories WHERE id = ?").bind(&id).fetch_one(self.pool()).await?;
        memory_from_row(&row)
    }

    pub async fn update_memory(&self, id: &str, content: &str) -> DbResult<()> {
        sqlx::query("UPDATE agent_memories SET content = ? WHERE id = ?").bind(content.trim()).bind(id).execute(self.pool()).await?;
        Ok(())
    }

    pub async fn delete_memory(&self, id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM agent_memories WHERE id = ?").bind(id).execute(self.pool()).await?;
        Ok(())
    }

    /// Statistiques par agent, calculées à partir des traces d'exécution.
    pub async fn agent_stats(&self) -> DbResult<Vec<AgentStat>> {
        use std::collections::HashMap;
        let mut stats: HashMap<String, AgentStat> = HashMap::new();

        for r in sqlx::query("SELECT agent_id, kind, is_error, COUNT(*) AS n FROM agent_steps GROUP BY agent_id, kind, is_error")
            .fetch_all(self.pool())
            .await?
        {
            let (kind, is_error, n): (String, i64, i64) = (r.try_get("kind")?, r.try_get("is_error")?, r.try_get("n")?);
            let s = stat(&mut stats, r.try_get("agent_id")?);
            match kind.as_str() {
                "input" => s.runs += n,
                "tool_call" => s.tool_calls += n,
                "decision" => s.decisions += n,
                _ => {}
            }
            if is_error != 0 {
                s.errors += n;
            }
        }
        for r in sqlx::query("SELECT agent_id, content FROM agent_steps WHERE kind = 'usage'").fetch_all(self.pool()).await? {
            let content: String = r.try_get("content")?;
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) else { continue };
            let s = stat(&mut stats, r.try_get("agent_id")?);
            s.input_tokens += v["input_tokens"].as_i64().unwrap_or(0);
            s.output_tokens += v["output_tokens"].as_i64().unwrap_or(0);
            if let Some(c) = v["cost_usd"].as_f64() {
                s.cost_usd = Some(s.cost_usd.unwrap_or(0.0) + c);
            }
        }
        for r in sqlx::query(
            "SELECT agent_id, AVG(secs) AS avg_secs FROM (SELECT agent_id, \
             (julianday(MAX(created_at)) - julianday(MIN(created_at))) * 86400.0 AS secs \
             FROM agent_steps WHERE kind != 'usage' GROUP BY task_id, agent_id) GROUP BY agent_id",
        )
        .fetch_all(self.pool())
        .await?
        {
            let avg: Option<f64> = r.try_get("avg_secs")?;
            stat(&mut stats, r.try_get("agent_id")?).avg_seconds = avg.unwrap_or(0.0);
        }
        for r in sqlx::query("SELECT to_agent_id AS agent_id, COUNT(*) AS n FROM agent_messages WHERE kind = 'rejection' GROUP BY to_agent_id")
            .fetch_all(self.pool())
            .await?
        {
            stat(&mut stats, r.try_get("agent_id")?).rejections = r.try_get("n")?;
        }
        let mut out: Vec<AgentStat> = stats.into_values().collect();
        out.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| a.agent_id.cmp(&b.agent_id)));
        Ok(out)
    }
}
