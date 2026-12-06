//! Conversations avec l'Assistant : sessions et tours.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

/// Une conversation. `owner` vide : application locale ou clé d'API.
#[derive(Debug, Clone, Serialize)]
pub struct AssistantSession {
    pub id: String,
    pub owner: String,
    pub title: String,
    pub provider: String,
    pub model: String,
    /// Tâche du tour en cours, s'il y en a un.
    pub running_task: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssistantTurn {
    pub id: String,
    pub session_id: String,
    pub seq: i64,
    /// `user` ou `assistant`.
    pub role: String,
    pub content: String,
    /// Tâche de l'orchestrateur qui a produit ce tour (réponses de l'Assistant).
    pub task_id: Option<String>,
    pub error: bool,
    pub created_at: DateTime<Utc>,
}

fn session_row(r: &SqliteRow) -> DbResult<AssistantSession> {
    Ok(AssistantSession {
        id: r.try_get("id")?,
        owner: r.try_get("owner")?,
        title: r.try_get("title")?,
        provider: r.try_get("provider")?,
        model: r.try_get("model")?,
        running_task: r.try_get("running_task")?,
        created_at: r.try_get("created_at")?,
        updated_at: r.try_get("updated_at")?,
    })
}

fn turn_row(r: &SqliteRow) -> DbResult<AssistantTurn> {
    Ok(AssistantTurn {
        id: r.try_get("id")?,
        session_id: r.try_get("session_id")?,
        seq: r.try_get("seq")?,
        role: r.try_get("role")?,
        content: r.try_get("content")?,
        task_id: r.try_get("task_id")?,
        error: r.try_get("error")?,
        created_at: r.try_get("created_at")?,
    })
}

fn not_found(id: &str) -> DbError {
    DbError::NotFound { entity: "assistant_session", id: id.to_owned() }
}

impl Db {
    pub async fn assistant_session_create(&self, owner: &str, provider: &str, model: &str) -> DbResult<AssistantSession> {
        let (id, now) = (new_id(), Utc::now());
        sqlx::query("INSERT INTO assistant_sessions (id, owner, title, provider, model, created_at, updated_at) VALUES (?, ?, '', ?, ?, ?, ?)")
            .bind(&id)
            .bind(owner)
            .bind(provider)
            .bind(model)
            .bind(now)
            .bind(now)
            .execute(self.pool())
            .await?;
        self.assistant_session_get(&id, owner).await
    }

    /// La session, si elle existe et appartient à `owner` : sinon la même erreur, qui ne révèle rien.
    pub async fn assistant_session_get(&self, id: &str, owner: &str) -> DbResult<AssistantSession> {
        let row = sqlx::query("SELECT * FROM assistant_sessions WHERE id = ? AND owner = ?").bind(id).bind(owner).fetch_optional(self.pool()).await?;
        row.as_ref().map(session_row).transpose()?.ok_or_else(|| not_found(id))
    }

    pub async fn assistant_session_list(&self, owner: &str) -> DbResult<Vec<AssistantSession>> {
        let rows = sqlx::query("SELECT * FROM assistant_sessions WHERE owner = ? ORDER BY updated_at DESC").bind(owner).fetch_all(self.pool()).await?;
        rows.iter().map(session_row).collect()
    }

    /// Titre, fournisseur ou modèle : seuls ceux fournis changent.
    pub async fn assistant_session_update(&self, id: &str, owner: &str, title: Option<&str>, provider: Option<&str>, model: Option<&str>) -> DbResult<()> {
        let res = sqlx::query("UPDATE assistant_sessions SET title = COALESCE(?, title), provider = COALESCE(?, provider), model = COALESCE(?, model) WHERE id = ? AND owner = ?")
            .bind(title)
            .bind(provider)
            .bind(model)
            .bind(id)
            .bind(owner)
            .execute(self.pool())
            .await?;
        if res.rows_affected() == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    pub async fn assistant_session_delete(&self, id: &str, owner: &str) -> DbResult<()> {
        let res = sqlx::query("DELETE FROM assistant_sessions WHERE id = ? AND owner = ?").bind(id).bind(owner).execute(self.pool()).await?;
        if res.rows_affected() == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    /// Usage interne (le propriétaire a déjà été vérifié).
    pub async fn assistant_session_set_running(&self, id: &str, task_id: Option<&str>) -> DbResult<()> {
        sqlx::query("UPDATE assistant_sessions SET running_task = ? WHERE id = ?").bind(task_id).bind(id).execute(self.pool()).await?;
        Ok(())
    }

    /// Libère la session seulement si `task_id` est encore son tour en cours : la fin d'un ancien tour ne doit pas
    /// effacer le suivant.
    pub async fn assistant_session_clear_running(&self, id: &str, task_id: &str) -> DbResult<()> {
        sqlx::query("UPDATE assistant_sessions SET running_task = NULL WHERE id = ? AND running_task = ?").bind(id).bind(task_id).execute(self.pool()).await?;
        Ok(())
    }

    /// Ajoute un tour à la suite des autres. Usage interne (le propriétaire a déjà été vérifié).
    ///
    /// Une seule instruction (le numéro est calculé dans l'insertion, sans lecture préalable qui pourrait se faire
    /// dépasser par une autre écriture). Pour une réponse déjà enregistrée pour cette tâche, renvoie le tour existant.
    pub async fn assistant_turn_append(&self, session_id: &str, role: &str, content: &str, task_id: Option<&str>, error: bool) -> DbResult<AssistantTurn> {
        let (id, now) = (new_id(), Utc::now());
        sqlx::query(
            "INSERT INTO assistant_turns (id, session_id, seq, role, content, task_id, error, created_at)
             SELECT ?, ?, COALESCE(MAX(seq), 0) + 1, ?, ?, ?, ?, ? FROM assistant_turns WHERE session_id = ?
             ON CONFLICT DO NOTHING",
        )
        .bind(&id)
        .bind(session_id)
        .bind(role)
        .bind(content)
        .bind(task_id)
        .bind(error)
        .bind(now)
        .bind(session_id)
        .execute(self.pool())
        .await?;
        sqlx::query("UPDATE assistant_sessions SET updated_at = ? WHERE id = ?").bind(now).bind(session_id).execute(self.pool()).await?;
        let row = match task_id {
            Some(task) => sqlx::query("SELECT * FROM assistant_turns WHERE task_id = ?").bind(task).fetch_one(self.pool()).await?,
            None => sqlx::query("SELECT * FROM assistant_turns WHERE id = ?").bind(&id).fetch_one(self.pool()).await?,
        };
        turn_row(&row)
    }

    pub async fn assistant_turns(&self, session_id: &str) -> DbResult<Vec<AssistantTurn>> {
        let rows = sqlx::query("SELECT * FROM assistant_turns WHERE session_id = ? ORDER BY seq").bind(session_id).fetch_all(self.pool()).await?;
        rows.iter().map(turn_row).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Db, DbError};

    #[tokio::test]
    async fn a_session_is_only_visible_to_its_owner() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let mine = db.assistant_session_create("sara", "ollama", "m").await?;
        assert!(matches!(db.assistant_session_get(&mine.id, "amine").await, Err(DbError::NotFound { .. })));
        assert!(db.assistant_session_list("amine").await?.is_empty());
        assert!(matches!(db.assistant_session_update(&mine.id, "amine", Some("x"), None, None).await, Err(DbError::NotFound { .. })));
        assert!(matches!(db.assistant_session_delete(&mine.id, "amine").await, Err(DbError::NotFound { .. })));
        // Rien n'a bougé pour la propriétaire.
        let still = db.assistant_session_get(&mine.id, "sara").await?;
        assert_eq!(still.title, "");
        assert_eq!(db.assistant_session_list("sara").await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn turns_are_numbered_in_order_and_follow_their_session() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("", "ollama", "m").await?;
        let first = db.assistant_turn_append(&s.id, "user", "bonjour", None, false).await?;
        db.assistant_turn_append(&s.id, "assistant", "salut", Some("t1"), false).await?;
        db.assistant_turn_append(&s.id, "user", "merci", None, false).await?;
        let turns = db.assistant_turns(&s.id).await?;
        assert_eq!(turns.iter().map(|t| t.seq).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(turns[1].task_id.as_deref(), Some("t1"));
        assert_eq!(first.seq, 1);
        assert!(db.assistant_session_get(&s.id, "").await?.updated_at >= s.updated_at);
        db.assistant_session_delete(&s.id, "").await?;
        assert!(db.assistant_turns(&s.id).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn appending_the_same_task_twice_keeps_one_turn() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("", "ollama", "m").await?;
        let first = db.assistant_turn_append(&s.id, "assistant", "réponse", Some("t1"), false).await?;
        let again = db.assistant_turn_append(&s.id, "assistant", "réponse bis", Some("t1"), true).await?;
        assert_eq!(first.id, again.id, "le second ajout renvoie le tour déjà enregistré");
        assert_eq!(db.assistant_turns(&s.id).await?.len(), 1);
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_appends_get_distinct_numbers() -> crate::DbResult<()> {
        let path = std::env::temp_dir().join(format!("agentforge-assistant-{}.db", crate::new_id()));
        let db = Db::open(&path).await?;
        let s = db.assistant_session_create("", "ollama", "m").await?;
        let handles: Vec<_> = (0..20)
            .map(|i| {
                let (db, id) = (db.clone(), s.id.clone());
                tokio::spawn(async move { db.assistant_turn_append(&id, "user", &format!("m{i}"), None, false).await })
            })
            .collect();
        for h in handles {
            h.await.map_err(|e| DbError::NotFound { entity: "join", id: e.to_string() })??;
        }
        let mut seqs: Vec<i64> = db.assistant_turns(&s.id).await?.iter().map(|t| t.seq).collect();
        seqs.sort_unstable();
        assert_eq!(seqs, (1..=20).collect::<Vec<i64>>());
        drop(db);
        let _ = std::fs::remove_file(&path);
        Ok(())
    }

    #[tokio::test]
    async fn a_finished_turn_does_not_release_a_newer_one() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("", "ollama", "m").await?;
        db.assistant_session_set_running(&s.id, Some("nouveau")).await?;
        db.assistant_session_clear_running(&s.id, "ancien").await?;
        assert_eq!(db.assistant_session_get(&s.id, "").await?.running_task.as_deref(), Some("nouveau"));
        db.assistant_session_clear_running(&s.id, "nouveau").await?;
        assert_eq!(db.assistant_session_get(&s.id, "").await?.running_task, None);
        Ok(())
    }

    #[tokio::test]
    async fn running_task_can_be_set_and_cleared() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("", "ollama", "m").await?;
        db.assistant_session_set_running(&s.id, Some("t1")).await?;
        assert_eq!(db.assistant_session_get(&s.id, "").await?.running_task.as_deref(), Some("t1"));
        db.assistant_session_set_running(&s.id, None).await?;
        assert_eq!(db.assistant_session_get(&s.id, "").await?.running_task, None);
        Ok(())
    }
}
