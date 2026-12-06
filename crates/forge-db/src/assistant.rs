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
    /// `ask` (demander avant chaque modification), `auto` (agir seul) ou `plan` (lire seulement).
    pub mode: String,
    /// Résumé des tours les plus anciens (vide tant que l'historique tient dans le contexte).
    pub summary: String,
    /// Numéro (`seq`) du dernier tour couvert par le résumé.
    pub summary_upto: i64,
    /// Partagée en lecture avec les autres membres de l'équipe.
    pub shared: bool,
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
    /// Les changements de ce tour ont été annulés.
    pub undone: bool,
    pub created_at: DateTime<Utc>,
}

/// Ce qu'un tour a créé ou modifié, de quoi l'annuler.
#[derive(Debug, Clone, Serialize)]
pub struct AssistantChange {
    pub task_id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub seq: i64,
    /// `created` ou `modified`.
    pub action: String,
    pub label: String,
    /// État avant le tour (absent pour un élément créé).
    pub before: Option<String>,
    /// État à la fin du tour.
    pub after: String,
}

fn session_row(r: &SqliteRow) -> DbResult<AssistantSession> {
    Ok(AssistantSession {
        id: r.try_get("id")?,
        owner: r.try_get("owner")?,
        title: r.try_get("title")?,
        provider: r.try_get("provider")?,
        model: r.try_get("model")?,
        mode: r.try_get("mode")?,
        summary: r.try_get("summary")?,
        summary_upto: r.try_get("summary_upto")?,
        shared: r.try_get::<i64, _>("shared")? != 0,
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
        undone: r.try_get("undone")?,
        created_at: r.try_get("created_at")?,
    })
}

fn change_row(r: &SqliteRow) -> DbResult<AssistantChange> {
    Ok(AssistantChange {
        task_id: r.try_get("task_id")?,
        entity_type: r.try_get("entity_type")?,
        entity_id: r.try_get("entity_id")?,
        seq: r.try_get("seq")?,
        action: r.try_get("action")?,
        label: r.try_get("label")?,
        before: r.try_get("before")?,
        after: r.try_get("after")?,
    })
}

fn not_found(id: &str) -> DbError {
    DbError::NotFound { entity: "assistant_session", id: id.to_owned() }
}

impl Db {
    pub async fn assistant_session_create(&self, owner: &str, provider: &str, model: &str, mode: &str) -> DbResult<AssistantSession> {
        let (id, now) = (new_id(), Utc::now());
        sqlx::query("INSERT INTO assistant_sessions (id, owner, title, provider, model, mode, created_at, updated_at) VALUES (?, ?, '', ?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(owner)
            .bind(provider)
            .bind(model)
            .bind(mode)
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

    /// Partage (ou arrêt du partage) : réservé à la propriétaire.
    pub async fn assistant_session_set_shared(&self, id: &str, owner: &str, shared: bool) -> DbResult<()> {
        let res = sqlx::query("UPDATE assistant_sessions SET shared = ? WHERE id = ? AND owner = ?").bind(i64::from(shared)).bind(id).bind(owner).execute(self.pool()).await?;
        if res.rows_affected() == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    /// Les conversations que d'autres membres ont partagées, avec le nom de leur propriétaire.
    pub async fn assistant_session_shared_list(&self, viewer: &str) -> DbResult<Vec<(AssistantSession, String)>> {
        let rows = sqlx::query("SELECT s.*, COALESCE(u.name, 'Membre') AS owner_name FROM assistant_sessions s LEFT JOIN users u ON u.id = s.owner WHERE s.shared = 1 AND s.owner <> ? ORDER BY s.updated_at DESC").bind(viewer).fetch_all(self.pool()).await?;
        rows.iter().map(|r| Ok((session_row(r)?, r.try_get("owner_name")?))).collect()
    }

    /// Une conversation partagée par un autre membre ; sinon la même erreur que si elle n'existait pas.
    pub async fn assistant_session_get_shared(&self, id: &str, viewer: &str) -> DbResult<(AssistantSession, String)> {
        let row = sqlx::query("SELECT s.*, COALESCE(u.name, 'Membre') AS owner_name FROM assistant_sessions s LEFT JOIN users u ON u.id = s.owner WHERE s.id = ? AND s.shared = 1 AND s.owner <> ?").bind(id).bind(viewer).fetch_optional(self.pool()).await?;
        match row {
            Some(r) => Ok((session_row(&r)?, r.try_get("owner_name")?)),
            None => Err(not_found(id)),
        }
    }

    /// Titre, fournisseur, modèle ou mode : seuls ceux fournis changent.
    pub async fn assistant_session_update(&self, id: &str, owner: &str, title: Option<&str>, provider: Option<&str>, model: Option<&str>, mode: Option<&str>) -> DbResult<()> {
        let res = sqlx::query("UPDATE assistant_sessions SET title = COALESCE(?, title), provider = COALESCE(?, provider), model = COALESCE(?, model), mode = COALESCE(?, mode) WHERE id = ? AND owner = ?")
            .bind(title)
            .bind(provider)
            .bind(model)
            .bind(mode)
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

    /// Enregistre le résumé des tours jusqu'au numéro `upto`. Usage interne (propriétaire déjà vérifié).
    pub async fn assistant_session_set_summary(&self, id: &str, summary: &str, upto: i64) -> DbResult<()> {
        sqlx::query("UPDATE assistant_sessions SET summary = ?, summary_upto = ? WHERE id = ?").bind(summary).bind(upto).bind(id).execute(self.pool()).await?;
        Ok(())
    }

    /// Le mode de la conversation dont `task_id` est le tour en cours (relu à chaque appel d'outil : changer de mode en
    /// plein tour prend effet tout de suite).
    pub async fn assistant_session_mode_for_task(&self, task_id: &str) -> DbResult<Option<String>> {
        let row = sqlx::query("SELECT mode FROM assistant_sessions WHERE running_task = ?").bind(task_id).fetch_optional(self.pool()).await?;
        row.map(|r| r.try_get("mode")).transpose().map_err(Into::into)
    }

    /// Propriétaire de la conversation dont `task_id` est un tour (en cours ou terminé), s'il y en a une.
    pub async fn assistant_owner_for_task(&self, task_id: &str) -> DbResult<Option<String>> {
        let row = sqlx::query("SELECT s.owner FROM assistant_sessions s WHERE s.running_task = ?1 OR EXISTS (SELECT 1 FROM assistant_turns t WHERE t.session_id = s.id AND t.task_id = ?1)")
            .bind(task_id)
            .fetch_optional(self.pool())
            .await?;
        row.map(|r| r.try_get("owner")).transpose().map_err(Into::into)
    }

    /// Propriétaire d'une tâche d'Assistant et partage de sa conversation ; `None` si ce n'est pas une tâche d'Assistant.
    pub async fn assistant_task_access(&self, task_id: &str) -> DbResult<Option<(String, bool)>> {
        let row = sqlx::query("SELECT s.owner, s.shared FROM assistant_sessions s WHERE s.running_task = ?1 OR EXISTS (SELECT 1 FROM assistant_turns t WHERE t.session_id = s.id AND t.task_id = ?1)")
            .bind(task_id)
            .fetch_optional(self.pool())
            .await?;
        row.map(|r| Ok((r.try_get("owner")?, r.try_get::<i64, _>("shared")? != 0))).transpose()
    }

    /// Les tâches des conversations des autres membres (en cours ou d'un tour passé) : à cacher des listes.
    pub async fn assistant_foreign_tasks(&self, viewer: &str) -> DbResult<std::collections::HashSet<String>> {
        let rows = sqlx::query(
            "SELECT s.running_task AS t FROM assistant_sessions s WHERE s.owner <> ?1 AND s.running_task IS NOT NULL
             UNION SELECT t.task_id AS t FROM assistant_turns t JOIN assistant_sessions s ON s.id = t.session_id WHERE s.owner <> ?1 AND t.task_id IS NOT NULL",
        )
        .bind(viewer)
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(|r| r.try_get::<String, _>("t").map_err(Into::into)).collect()
    }

    /// Note qu'un tour a touché à un élément. Le premier « avant » et le dernier « après » sont conservés ; l'action
    /// (créé ou modifié) vient du premier contact.
    pub async fn assistant_journal_touch(&self, task_id: &str, entity_type: &str, entity_id: &str, label: &str, before: Option<&str>, after: &str) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO assistant_changes (task_id, entity_type, entity_id, seq, action, label, before, after)
             SELECT ?, ?, ?, COALESCE(MAX(seq), 0) + 1, ?, ?, ?, ? FROM assistant_changes WHERE task_id = ?
             ON CONFLICT(task_id, entity_type, entity_id) DO UPDATE SET label = excluded.label, after = excluded.after",
        )
        .bind(task_id)
        .bind(entity_type)
        .bind(entity_id)
        .bind(if before.is_some() { "modified" } else { "created" })
        .bind(label)
        .bind(before)
        .bind(after)
        .bind(task_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn assistant_journal(&self, task_id: &str) -> DbResult<Vec<AssistantChange>> {
        let rows = sqlx::query("SELECT * FROM assistant_changes WHERE task_id = ? ORDER BY seq").bind(task_id).fetch_all(self.pool()).await?;
        rows.iter().map(change_row).collect()
    }

    /// Nombre de changements par tâche (les tâches sans changement n'apparaissent pas).
    pub async fn assistant_journal_counts(&self, task_ids: &[String]) -> DbResult<std::collections::HashMap<String, i64>> {
        let mut out = std::collections::HashMap::new();
        for id in task_ids {
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assistant_changes WHERE task_id = ?").bind(id).fetch_one(self.pool()).await?;
            if n > 0 {
                out.insert(id.clone(), n);
            }
        }
        Ok(out)
    }

    pub async fn assistant_turn_mark_undone(&self, session_id: &str, task_id: &str) -> DbResult<()> {
        sqlx::query("UPDATE assistant_turns SET undone = 1 WHERE session_id = ? AND task_id = ?").bind(session_id).bind(task_id).execute(self.pool()).await?;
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
        let mine = db.assistant_session_create("sara", "ollama", "m", "auto").await?;
        assert!(matches!(db.assistant_session_get(&mine.id, "amine").await, Err(DbError::NotFound { .. })));
        assert!(db.assistant_session_list("amine").await?.is_empty());
        assert!(matches!(db.assistant_session_update(&mine.id, "amine", Some("x"), None, None, None).await, Err(DbError::NotFound { .. })));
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
        let s = db.assistant_session_create("", "ollama", "m", "auto").await?;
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
        let s = db.assistant_session_create("", "ollama", "m", "auto").await?;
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
        let s = db.assistant_session_create("", "ollama", "m", "auto").await?;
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
        let s = db.assistant_session_create("", "ollama", "m", "auto").await?;
        db.assistant_session_set_running(&s.id, Some("nouveau")).await?;
        db.assistant_session_clear_running(&s.id, "ancien").await?;
        assert_eq!(db.assistant_session_get(&s.id, "").await?.running_task.as_deref(), Some("nouveau"));
        db.assistant_session_clear_running(&s.id, "nouveau").await?;
        assert_eq!(db.assistant_session_get(&s.id, "").await?.running_task, None);
        Ok(())
    }

    #[tokio::test]
    async fn a_new_session_has_the_requested_mode_and_it_can_change() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("sara", "ollama", "m", "ask").await?;
        assert_eq!(s.mode, "ask");
        db.assistant_session_update(&s.id, "sara", None, None, None, Some("plan")).await?;
        assert_eq!(db.assistant_session_get(&s.id, "sara").await?.mode, "plan");
        // Sans mode fourni, il ne bouge pas.
        db.assistant_session_update(&s.id, "sara", Some("Titre"), None, None, None).await?;
        assert_eq!(db.assistant_session_get(&s.id, "sara").await?.mode, "plan");
        Ok(())
    }

    #[tokio::test]
    async fn a_summary_is_stored_with_the_last_turn_it_covers() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("", "ollama", "m", "auto").await?;
        assert_eq!((s.summary.as_str(), s.summary_upto), ("", 0));
        db.assistant_session_set_summary(&s.id, "S", 4).await?;
        let got = db.assistant_session_get(&s.id, "").await?;
        assert_eq!((got.summary.as_str(), got.summary_upto), ("S", 4));
        Ok(())
    }

    #[tokio::test]
    async fn the_mode_is_found_from_the_running_task() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("", "ollama", "m", "ask").await?;
        assert_eq!(db.assistant_session_mode_for_task("t1").await?, None);
        db.assistant_session_set_running(&s.id, Some("t1")).await?;
        assert_eq!(db.assistant_session_mode_for_task("t1").await?.as_deref(), Some("ask"));
        let sara = db.assistant_session_create("sara", "ollama", "m", "ask").await?;
        db.assistant_turn_append(&sara.id, "assistant", "fait", Some("t9"), false).await?;
        assert_eq!(db.assistant_owner_for_task("t9").await?.as_deref(), Some("sara"));
        assert_eq!(db.assistant_owner_for_task("t1").await?.as_deref(), Some(""));
        assert_eq!(db.assistant_owner_for_task("inconnue").await?, None);
        Ok(())
    }

    #[tokio::test]
    async fn the_journal_keeps_the_first_before_and_the_last_after() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        db.assistant_journal_touch("t1", "pipeline", "p1", "Pipeline P modifié", Some("avant"), "milieu").await?;
        db.assistant_journal_touch("t1", "pipeline", "p1", "Pipeline P modifié (2)", Some("milieu"), "apres").await?;
        db.assistant_journal_touch("t1", "agent", "a1", "Agent A créé", None, "{a}").await?;
        db.assistant_journal_touch("t1", "agent", "a1", "Agent A créé", Some("ignoré"), "{a2}").await?;
        let j = db.assistant_journal("t1").await?;
        assert_eq!(j.len(), 2, "une ligne par élément");
        assert_eq!((j[0].entity_id.as_str(), j[0].action.as_str(), j[0].before.as_deref(), j[0].after.as_str()), ("p1", "modified", Some("avant"), "apres"));
        assert_eq!((j[1].entity_id.as_str(), j[1].action.as_str(), j[1].before.as_deref(), j[1].after.as_str()), ("a1", "created", None, "{a2}"));
        assert_eq!(j[0].label, "Pipeline P modifié (2)");
        Ok(())
    }

    #[tokio::test]
    async fn the_journal_lists_changes_in_order_and_counts_them() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        for (i, id) in ["x", "y", "z"].iter().enumerate() {
            db.assistant_journal_touch("t1", "agent", id, "l", None, &format!("{i}")).await?;
        }
        db.assistant_journal_touch("t2", "skill", "k", "l", None, "{}").await?;
        assert_eq!(db.assistant_journal("t1").await?.iter().map(|c| c.entity_id.clone()).collect::<Vec<_>>(), ["x", "y", "z"]);
        let counts = db.assistant_journal_counts(&["t1".into(), "t2".into(), "t3".into()]).await?;
        assert_eq!((counts.get("t1"), counts.get("t2"), counts.get("t3")), (Some(&3), Some(&1), None));
        Ok(())
    }

    #[tokio::test]
    async fn a_turn_can_be_marked_undone() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("", "ollama", "m", "auto").await?;
        db.assistant_turn_append(&s.id, "assistant", "fait", Some("t1"), false).await?;
        assert!(!db.assistant_turns(&s.id).await?[0].undone);
        db.assistant_turn_mark_undone(&s.id, "t1").await?;
        assert!(db.assistant_turns(&s.id).await?[0].undone);
        Ok(())
    }

    #[tokio::test]
    async fn running_task_can_be_set_and_cleared() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("", "ollama", "m", "auto").await?;
        db.assistant_session_set_running(&s.id, Some("t1")).await?;
        assert_eq!(db.assistant_session_get(&s.id, "").await?.running_task.as_deref(), Some("t1"));
        db.assistant_session_set_running(&s.id, None).await?;
        assert_eq!(db.assistant_session_get(&s.id, "").await?.running_task, None);
        Ok(())
    }

    #[tokio::test]
    async fn sharing_is_off_by_default_and_only_the_owner_toggles_it() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("sara", "ollama", "m", "auto").await?;
        assert!(!s.shared);
        assert!(matches!(db.assistant_session_set_shared(&s.id, "amine", true).await, Err(DbError::NotFound { .. })));
        db.assistant_session_set_shared(&s.id, "sara", true).await?;
        assert!(db.assistant_session_get(&s.id, "sara").await?.shared);
        db.assistant_session_set_shared(&s.id, "sara", false).await?;
        assert!(!db.assistant_session_get(&s.id, "sara").await?.shared);
        Ok(())
    }

    #[tokio::test]
    async fn the_shared_list_holds_other_members_shared_sessions_only() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let sara = db.user_create("sara@x.fr", "Sara", "editor", "h").await?;
        let amine = db.user_create("amine@x.fr", "Amine", "editor", "h").await?;
        let shared = db.assistant_session_create(&sara.id, "ollama", "m", "ask").await?;
        db.assistant_session_set_shared(&shared.id, &sara.id, true).await?;
        db.assistant_session_create(&sara.id, "ollama", "m", "ask").await?; // non partagée
        let mine = db.assistant_session_create(&amine.id, "ollama", "m", "ask").await?;
        db.assistant_session_set_shared(&mine.id, &amine.id, true).await?; // la sienne : pas dans « partagées avec moi »
        let list = db.assistant_session_shared_list(&amine.id).await?;
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].0.id.as_str(), list[0].1.as_str()), (shared.id.as_str(), "Sara"));
        assert!(db.assistant_session_shared_list(&sara.id).await?.iter().all(|(s, _)| s.owner != sara.id));
        Ok(())
    }

    #[tokio::test]
    async fn an_unshared_session_is_not_found_by_others() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let s = db.assistant_session_create("sara", "ollama", "m", "ask").await?;
        assert!(matches!(db.assistant_session_get_shared(&s.id, "amine").await, Err(DbError::NotFound { .. })));
        db.assistant_session_set_shared(&s.id, "sara", true).await?;
        assert_eq!(db.assistant_session_get_shared(&s.id, "amine").await?.0.id, s.id);
        assert!(matches!(db.assistant_session_get_shared(&s.id, "sara").await, Err(DbError::NotFound { .. })), "le propriétaire passe par sa propre lecture");
        db.assistant_session_set_shared(&s.id, "sara", false).await?;
        assert!(matches!(db.assistant_session_get_shared(&s.id, "amine").await, Err(DbError::NotFound { .. })));
        Ok(())
    }
}
