use forge_core::models::DashboardStats;
use serde_json::Value;
use sqlx::Row;

use crate::{Db, DbResult};

impl Db {
    pub async fn get_setting(&self, key: &str) -> DbResult<Option<Value>> {
        let raw: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = ?").bind(key).fetch_optional(self.pool()).await?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub async fn set_setting(&self, key: &str, value: &Value) -> DbResult<()> {
        sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(key)
            .bind(serde_json::to_string(value)?)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Indicateurs agrégés pour le dashboard.
    pub async fn dashboard_stats(&self) -> DbResult<DashboardStats> {
        let row = sqlx::query(
            "SELECT \
               (SELECT COUNT(*) FROM agents) AS agents_total, \
               (SELECT COUNT(*) FROM pipelines) AS pipelines_total, \
               (SELECT COUNT(*) FROM pipelines WHERE enabled = 1) AS pipelines_enabled, \
               (SELECT COUNT(*) FROM tasks) AS tasks_total, \
               (SELECT COUNT(*) FROM tasks WHERE status IN ('pending', 'running')) AS tasks_active, \
               (SELECT COUNT(*) FROM tasks WHERE status = 'succeeded') AS tasks_succeeded, \
               (SELECT COUNT(*) FROM tasks WHERE status = 'failed') AS tasks_failed, \
               (SELECT COUNT(*) FROM skills WHERE origin = 'learned' AND status = 'approved') AS skills_learned, \
               (SELECT COUNT(*) FROM skills WHERE origin = 'learned' AND status = 'pending') AS skills_pending",
        )
        .fetch_one(self.pool())
        .await?;
        let (ok, ko): (i64, i64) = (row.try_get("tasks_succeeded")?, row.try_get("tasks_failed")?);
        Ok(DashboardStats {
            agents_total: row.try_get("agents_total")?,
            pipelines_total: row.try_get("pipelines_total")?,
            pipelines_enabled: row.try_get("pipelines_enabled")?,
            tasks_total: row.try_get("tasks_total")?,
            tasks_active: row.try_get("tasks_active")?,
            tasks_succeeded: ok,
            tasks_failed: ko,
            // Taux sur les tâches terminées (réussies ou en échec) ; absent s'il n'y en a pas encore.
            success_rate: (ok + ko > 0).then(|| ok as f64 / (ok + ko) as f64),
            skills_learned: row.try_get("skills_learned")?,
            skills_pending: row.try_get("skills_pending")?,
        })
    }
}
