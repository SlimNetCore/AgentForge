use chrono::Utc;
use forge_core::models::{Task, TaskStatus};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

fn from_row(r: &SqliteRow) -> DbResult<Task> {
    let output: Option<String> = r.try_get("output")?;
    Ok(Task {
        id: r.try_get("id")?,
        pipeline_id: r.try_get("pipeline_id")?,
        agent_id: r.try_get("agent_id")?,
        title: r.try_get("title")?,
        external_ref: r.try_get("external_ref")?,
        status: r.try_get::<String, _>("status")?.parse()?,
        input: serde_json::from_str(&r.try_get::<String, _>("input")?)?,
        output: output.map(|s| serde_json::from_str(&s)).transpose()?,
        error: r.try_get("error")?,
        created_at: r.try_get("created_at")?,
        finished_at: r.try_get("finished_at")?,
    })
}

impl Db {
    /// Note qui a lancé l'exécution (espace d'équipe).
    pub async fn set_task_started_by(&self, task_id: &str, name: &str) -> DbResult<()> {
        sqlx::query("UPDATE tasks SET started_by = ? WHERE id = ?").bind(name).bind(task_id).execute(self.pool()).await?;
        Ok(())
    }

    pub async fn task_started_by(&self, task_id: &str) -> DbResult<Option<String>> {
        Ok(sqlx::query_scalar::<_, Option<String>>("SELECT started_by FROM tasks WHERE id = ?").bind(task_id).fetch_optional(self.pool()).await?.flatten())
    }

    /// Note le compte (identifiant) du membre qui a lancé l'exécution ; une chaîne vide efface le lanceur.
    pub async fn set_task_started_user(&self, task_id: &str, user_id: &str) -> DbResult<()> {
        sqlx::query("UPDATE tasks SET started_user = ? WHERE id = ?").bind(user_id).bind(task_id).execute(self.pool()).await?;
        Ok(())
    }

    /// Compte du membre qui a lancé l'exécution ; `None` pour un déclencheur ou une clé d'API.
    pub async fn task_started_user(&self, task_id: &str) -> DbResult<Option<String>> {
        Ok(sqlx::query_scalar::<_, Option<String>>("SELECT started_user FROM tasks WHERE id = ?").bind(task_id).fetch_optional(self.pool()).await?.flatten().filter(|u| !u.is_empty()))
    }

    pub async fn create_task(&self, t: &Task) -> DbResult<Task> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO tasks (id, pipeline_id, agent_id, title, external_ref, status, input, \
             created_at) VALUES (?, ?, ?, ?, ?, 'pending', ?, ?)",
        )
        .bind(&id)
        .bind(&t.pipeline_id)
        .bind(&t.agent_id)
        .bind(&t.title)
        .bind(&t.external_ref)
        .bind(serde_json::to_string(&t.input)?)
        .bind(Utc::now())
        .execute(self.pool())
        .await?;
        self.get_task(&id).await
    }

    pub async fn get_task(&self, id: &str) -> DbResult<Task> {
        let row = sqlx::query("SELECT * FROM tasks WHERE id = ?")
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or_else(|| DbError::NotFound { entity: "task", id: id.to_owned() })?;
        from_row(&row)
    }

    /// Vrai si une tâche existe déjà pour ce pipeline et cette référence externe (dédup scheduler).
    pub async fn task_exists_for_ref(&self, pipeline_id: &str, external_ref: &str) -> DbResult<bool> {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE pipeline_id = ? AND external_ref = ?")
            .bind(pipeline_id)
            .bind(external_ref)
            .fetch_one(self.pool())
            .await?;
        Ok(n > 0)
    }

    pub async fn list_tasks(&self, limit: i64) -> DbResult<Vec<Task>> {
        sqlx::query("SELECT * FROM tasks ORDER BY created_at DESC LIMIT ?")
            .bind(limit)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }

    /// Met à jour le statut ; `finished_at` est posé pour les états terminaux.
    pub async fn finish_task(
        &self,
        id: &str,
        status: TaskStatus,
        output: Option<&serde_json::Value>,
        error: Option<&str>,
    ) -> DbResult<()> {
        let terminal = !matches!(status, TaskStatus::Pending | TaskStatus::Running);
        let output = output.map(serde_json::to_string).transpose()?;
        let res = sqlx::query(
            "UPDATE tasks SET status = ?, output = ?, error = ?, finished_at = ? WHERE id = ?",
        )
        .bind(status.as_str())
        .bind(output)
        .bind(error)
        .bind(terminal.then(Utc::now))
        .bind(id)
        .execute(self.pool())
        .await?;
        if res.rows_affected() == 0 {
            return Err(DbError::NotFound { entity: "task", id: id.to_owned() });
        }
        Ok(())
    }
}

impl Db {
    /// Sorties des agents déjà terminés d'une tâche (pour la reprise).
    pub async fn node_outputs(&self, task_id: &str) -> DbResult<std::collections::HashMap<String, String>> {
        use sqlx::Row;
        let rows = sqlx::query("SELECT agent_id, output FROM task_node_outputs WHERE task_id = ?")
            .bind(task_id)
            .fetch_all(self.pool())
            .await?;
        let mut out = std::collections::HashMap::new();
        for r in rows {
            out.insert(r.try_get::<String, _>("agent_id")?, r.try_get::<String, _>("output")?);
        }
        Ok(out)
    }

    pub async fn save_node_output(&self, task_id: &str, agent_id: &str, output: &str) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO task_node_outputs (task_id, agent_id, output, created_at) VALUES (?, ?, ?, ?) \
             ON CONFLICT(task_id, agent_id) DO UPDATE SET output = excluded.output, created_at = excluded.created_at",
        )
        .bind(task_id)
        .bind(agent_id)
        .bind(output)
        .bind(Utc::now())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn delete_node_outputs(&self, task_id: &str, agent_ids: &[String]) -> DbResult<()> {
        for id in agent_ids {
            sqlx::query("DELETE FROM task_node_outputs WHERE task_id = ? AND agent_id = ?")
                .bind(task_id)
                .bind(id)
                .execute(self.pool())
                .await?;
        }
        Ok(())
    }

    /// Au démarrage : les tâches restées « en cours » n'ont plus de processus ; elles passent en échec (reprise possible).
    pub async fn fail_orphan_tasks(&self) -> DbResult<u64> {
        let res = sqlx::query(
            "UPDATE tasks SET status = 'failed', finished_at = ?, \
             error = 'Exécution interrompue par la fermeture de l''application. Utilisez « Reprendre ».' \
             WHERE status IN ('running', 'pending')",
        )
        .bind(Utc::now())
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected())
    }
}

impl Db {
    /// Supprime une tâche et sa trace (étapes, échanges et sorties intermédiaires suivent par cascade).
    pub async fn delete_task(&self, id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM tasks WHERE id = ?").bind(id).execute(self.pool()).await?;
        Ok(())
    }
}
