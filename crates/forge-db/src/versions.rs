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
        number: r.try_get("number")?,
        content: r.try_get("content")?,
        created_at: r.try_get("created_at")?,
    })
}

impl Db {
    /// Enregistre une version ; ignorée si elle est identique à la dernière. Les plus anciennes sont purgées.
    pub async fn add_version(&self, entity_type: &str, entity_id: &str, label: &str, content: &str) -> DbResult<()> {
        self.save_version(entity_type, entity_id, label, content).await.map(|_| ())
    }

    /// Comme [`Db::add_version`], et renvoie la version : la nouvelle, ou la dernière si le contenu n'a pas changé
    /// (elle prend alors le nom donné, s'il y en a un).
    pub async fn save_version(&self, entity_type: &str, entity_id: &str, label: &str, content: &str) -> DbResult<Version> {
        let last = sqlx::query("SELECT * FROM versions WHERE entity_type = ? AND entity_id = ? ORDER BY number DESC, created_at DESC, rowid DESC LIMIT 1")
            .bind(entity_type)
            .bind(entity_id)
            .fetch_optional(self.pool())
            .await?
            .as_ref()
            .map(from_row)
            .transpose()?;
        if let Some(mut same) = last.clone().filter(|l| l.content == content) {
            if !label.is_empty() && same.label != label {
                self.set_version_label(&same.id, label).await?;
                label.clone_into(&mut same.label);
            }
            return Ok(same);
        }
        let id = new_id();
        sqlx::query("INSERT INTO versions (id, entity_type, entity_id, label, content, created_at, number) VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(entity_type)
            .bind(entity_id)
            .bind(label)
            .bind(content)
            .bind(Utc::now())
            .bind(last.map_or(1, |l| l.number + 1))
            .execute(self.pool())
            .await?;
        sqlx::query(
            "DELETE FROM versions WHERE entity_type = ? AND entity_id = ? AND id NOT IN \
             (SELECT id FROM versions WHERE entity_type = ? AND entity_id = ? ORDER BY number DESC, created_at DESC, rowid DESC LIMIT ?)",
        )
        .bind(entity_type)
        .bind(entity_id)
        .bind(entity_type)
        .bind(entity_id)
        .bind(MAX_VERSIONS)
        .execute(self.pool())
        .await?;
        self.get_version(&id).await
    }

    pub async fn set_version_label(&self, id: &str, label: &str) -> DbResult<()> {
        sqlx::query("UPDATE versions SET label = ? WHERE id = ?").bind(label.trim()).bind(id).execute(self.pool()).await?;
        Ok(())
    }

    /// Versions d'une entité, de la plus récente à la plus ancienne.
    pub async fn list_versions(&self, entity_type: &str, entity_id: &str) -> DbResult<Vec<Version>> {
        sqlx::query("SELECT * FROM versions WHERE entity_type = ? AND entity_id = ? ORDER BY number DESC, created_at DESC, rowid DESC")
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
    /// Outils réellement appelés par chaque agent, toutes exécutions confondues : (agent, outil, appels).
    pub async fn agent_tool_usage(&self) -> DbResult<Vec<(String, String, i64)>> {
        let rows = sqlx::query("SELECT agent_id, name, COUNT(*) AS n FROM agent_steps WHERE kind = 'tool_call' AND name IS NOT NULL GROUP BY agent_id, name")
            .fetch_all(self.pool())
            .await?;
        rows.iter().map(|r| Ok((r.try_get("agent_id")?, r.try_get("name")?, r.try_get("n")?))).collect()
    }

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

impl Db {
    /// Identifiants des connexions attribuées à l'agent (vide = connecteurs globaux).
    pub async fn agent_connection_ids(&self, agent_id: &str) -> DbResult<Vec<String>> {
        let row = sqlx::query("SELECT connections FROM agent_connections WHERE agent_id = ?")
            .bind(agent_id)
            .fetch_optional(self.pool())
            .await?;
        match row {
            Some(r) => Ok(serde_json::from_str(&r.try_get::<String, _>("connections")?)?),
            None => Ok(Vec::new()),
        }
    }

    pub async fn set_agent_connections(&self, agent_id: &str, ids: &[String]) -> DbResult<()> {
        if ids.is_empty() {
            sqlx::query("DELETE FROM agent_connections WHERE agent_id = ?").bind(agent_id).execute(self.pool()).await?;
        } else {
            sqlx::query(
                "INSERT INTO agent_connections (agent_id, connections) VALUES (?, ?) \
                 ON CONFLICT(agent_id) DO UPDATE SET connections = excluded.connections",
            )
            .bind(agent_id)
            .bind(serde_json::to_string(ids)?)
            .execute(self.pool())
            .await?;
        }
        Ok(())
    }
}

impl Db {
    /// Options de l'agent ; valeurs par défaut s'il n'en a pas.
    pub async fn agent_options(&self, agent_id: &str) -> DbResult<forge_core::models::AgentOptions> {
        let row = sqlx::query("SELECT options FROM agent_options WHERE agent_id = ?").bind(agent_id).fetch_optional(self.pool()).await?;
        match row {
            Some(r) => Ok(serde_json::from_str(&r.try_get::<String, _>("options")?)?),
            None => Ok(forge_core::models::AgentOptions::default()),
        }
    }

    pub async fn set_agent_options(&self, agent_id: &str, options: &forge_core::models::AgentOptions) -> DbResult<()> {
        sqlx::query("INSERT INTO agent_options (agent_id, options) VALUES (?, ?) ON CONFLICT(agent_id) DO UPDATE SET options = excluded.options")
            .bind(agent_id)
            .bind(serde_json::to_string(options)?)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}

impl Db {
    /// Activité des `days` derniers jours (jours sans activité omis), du plus ancien au plus récent.
    pub async fn daily_stats(&self, days: i64) -> DbResult<Vec<forge_core::models::DailyStat>> {
        use forge_core::models::DailyStat;
        use std::collections::BTreeMap;
        let since = Utc::now() - chrono::Duration::days(days.clamp(1, 366));
        let mut by_day: BTreeMap<String, DailyStat> = BTreeMap::new();
        for r in sqlx::query("SELECT substr(created_at, 1, 10) AS day, status, COUNT(*) AS n FROM tasks WHERE created_at >= ? GROUP BY day, status")
            .bind(since)
            .fetch_all(self.pool())
            .await?
        {
            let (day, status, n): (String, String, i64) = (r.try_get("day")?, r.try_get("status")?, r.try_get("n")?);
            let s = by_day.entry(day.clone()).or_insert_with(|| DailyStat { day, ..DailyStat::default() });
            match status.as_str() {
                "succeeded" => s.succeeded += n,
                "failed" => s.failed += n,
                "cancelled" => s.cancelled += n,
                _ => {}
            }
        }
        for r in sqlx::query("SELECT substr(created_at, 1, 10) AS day, content FROM agent_steps WHERE kind = 'usage' AND created_at >= ?")
            .bind(since)
            .fetch_all(self.pool())
            .await?
        {
            let (day, content): (String, String) = (r.try_get("day")?, r.try_get("content")?);
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) else { continue };
            let s = by_day.entry(day.clone()).or_insert_with(|| DailyStat { day, ..DailyStat::default() });
            s.input_tokens += v["input_tokens"].as_i64().unwrap_or(0);
            s.output_tokens += v["output_tokens"].as_i64().unwrap_or(0);
            if let Some(c) = v["cost_usd"].as_f64() {
                s.cost_usd = Some(s.cost_usd.unwrap_or(0.0) + c);
            }
        }
        Ok(by_day.into_values().collect())
    }

    /// Résumé des réglages de chaque agent (pastilles du canevas).
    pub async fn agent_badges(&self) -> DbResult<Vec<forge_core::models::AgentBadges>> {
        let mut out = Vec::new();
        for a in self.list_agents().await? {
            let opts = self.agent_options(&a.id).await.unwrap_or_default();
            out.push(forge_core::models::AgentBadges {
                connections: self.agent_connection_ids(&a.id).await?.iter().filter(|c| !c.starts_with("mcp:")).count() as i64,
                tools: self.agent_tools(&a.id).await?.map(|t| t.len() as i64),
                skills: self.skills_for_agent(&a.id).await?.len() as i64,
                memories: self.list_memories(&a.id).await?.len() as i64,
                delegates: opts.delegates.len() as i64,
                confirm_tools: opts.confirm_tools.len() as i64,
                ask_user: opts.ask_user,
                node: opts.node.as_ref().and_then(|n| serde_json::to_value(n).ok()).and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(str::to_owned)),
                agent_id: a.id,
            });
        }
        Ok(out)
    }
}

/// Activité d'un pipeline : exécutions, résultats, jetons et coût (toutes exécutions confondues).
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct PipelineUsage {
    pub pipeline_id: String,
    pub runs: i64,
    pub succeeded: i64,
    pub failed: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: Option<f64>,
    /// Coût et exécutions des 7 derniers jours, et des 7 jours précédents (tendance).
    pub runs_last_7d: i64,
    pub runs_prev_7d: i64,
    pub cost_last_7d: Option<f64>,
    pub cost_prev_7d: Option<f64>,
}

impl Db {
    pub async fn pipeline_usage(&self) -> DbResult<Vec<PipelineUsage>> {
        use std::collections::HashMap;
        let now = Utc::now();
        let (d7, d14) = (now - chrono::Duration::days(7), now - chrono::Duration::days(14));
        let mut map: HashMap<String, PipelineUsage> = HashMap::new();
        let entry = |map: &mut HashMap<String, PipelineUsage>, id: String| -> String {
            map.entry(id.clone()).or_insert_with(|| PipelineUsage { pipeline_id: id.clone(), ..PipelineUsage::default() });
            id
        };
        for r in sqlx::query("SELECT pipeline_id, status, created_at FROM tasks WHERE pipeline_id IS NOT NULL").fetch_all(self.pool()).await? {
            let id = entry(&mut map, r.try_get("pipeline_id")?);
            let status: String = r.try_get("status")?;
            let created: chrono::DateTime<Utc> = r.try_get("created_at")?;
            let u = map.entry(id).or_default();
            u.runs += 1;
            match status.as_str() {
                "succeeded" => u.succeeded += 1,
                "failed" => u.failed += 1,
                _ => {}
            }
            if created >= d7 {
                u.runs_last_7d += 1;
            } else if created >= d14 {
                u.runs_prev_7d += 1;
            }
        }
        for r in sqlx::query(
            "SELECT t.pipeline_id AS pid, t.created_at AS created, s.content AS content FROM agent_steps s \
             JOIN tasks t ON t.id = s.task_id WHERE s.kind = 'usage' AND t.pipeline_id IS NOT NULL",
        )
        .fetch_all(self.pool())
        .await?
        {
            let id = entry(&mut map, r.try_get("pid")?);
            let created: chrono::DateTime<Utc> = r.try_get("created")?;
            let content: String = r.try_get("content")?;
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) else { continue };
            let u = map.entry(id).or_default();
            u.input_tokens += v["input_tokens"].as_i64().unwrap_or(0);
            u.output_tokens += v["output_tokens"].as_i64().unwrap_or(0);
            if let Some(c) = v["cost_usd"].as_f64() {
                u.cost_usd = Some(u.cost_usd.unwrap_or(0.0) + c);
                if created >= d7 {
                    u.cost_last_7d = Some(u.cost_last_7d.unwrap_or(0.0) + c);
                } else if created >= d14 {
                    u.cost_prev_7d = Some(u.cost_prev_7d.unwrap_or(0.0) + c);
                }
            }
        }
        let mut out: Vec<PipelineUsage> = map.into_values().collect();
        out.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| a.pipeline_id.cmp(&b.pipeline_id)));
        Ok(out)
    }
}
