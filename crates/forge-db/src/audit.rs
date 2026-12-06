//! Journal d'audit : chaque action d'un agent sur l'extérieur (appel d'outil), qui l'a faite, quand, et son issue.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub task_id: String,
    pub pipeline_id: Option<String>,
    pub agent_id: String,
    pub agent_name: String,
    pub tool: String,
    /// Arguments de l'appel (secrets masqués si le pipeline le demande), tronqués.
    pub detail: String,
    /// « ok », « error » ou « denied » (refusé par un humain).
    pub outcome: String,
    /// Nombre de secrets ou données personnelles masqués dans le résultat.
    pub redacted: i64,
    pub duration_ms: i64,
}

/// Entrées conservées : les plus anciennes sont purgées au-delà.
const MAX_ENTRIES: i64 = 20_000;

fn from_row(r: &SqliteRow) -> DbResult<AuditEntry> {
    Ok(AuditEntry {
        id: r.try_get("id")?,
        created_at: r.try_get("created_at")?,
        task_id: r.try_get("task_id")?,
        pipeline_id: r.try_get("pipeline_id")?,
        agent_id: r.try_get("agent_id")?,
        agent_name: r.try_get("agent_name")?,
        tool: r.try_get("tool")?,
        detail: r.try_get("detail")?,
        outcome: r.try_get("outcome")?,
        redacted: r.try_get("redacted")?,
        duration_ms: r.try_get("duration_ms")?,
    })
}

impl Db {
    pub async fn add_audit(&self, e: &AuditEntry) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO audit_log (id, created_at, task_id, pipeline_id, agent_id, agent_name, tool, detail, outcome, redacted, duration_ms) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(new_id())
        .bind(e.created_at)
        .bind(&e.task_id)
        .bind(&e.pipeline_id)
        .bind(&e.agent_id)
        .bind(&e.agent_name)
        .bind(&e.tool)
        .bind(&e.detail)
        .bind(&e.outcome)
        .bind(e.redacted)
        .bind(e.duration_ms)
        .execute(self.pool())
        .await?;
        sqlx::query("DELETE FROM audit_log WHERE rowid <= (SELECT MAX(rowid) FROM audit_log) - ?").bind(MAX_ENTRIES).execute(self.pool()).await?;
        Ok(())
    }

    /// Entrées les plus récentes d'abord, pour un pipeline ou pour tous.
    pub async fn list_audit(&self, pipeline_id: Option<&str>, limit: i64) -> DbResult<Vec<AuditEntry>> {
        let limit = limit.clamp(1, 5000);
        let rows = match pipeline_id {
            Some(pid) => sqlx::query("SELECT * FROM audit_log WHERE pipeline_id = ? ORDER BY rowid DESC LIMIT ?").bind(pid).bind(limit).fetch_all(self.pool()).await?,
            None => sqlx::query("SELECT * FROM audit_log ORDER BY rowid DESC LIMIT ?").bind(limit).fetch_all(self.pool()).await?,
        };
        rows.iter().map(from_row).collect()
    }
}
