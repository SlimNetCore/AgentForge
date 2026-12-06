//! Conversations du chat de connaissance : à leur propriétaire, partageables en lecture.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

/// Nombre de conversations gardées par membre et par agent ; les plus anciennes sortent.
pub const KEEP_PER_AGENT: i64 = 30;

/// Une conversation. `owner` vide : application locale ou clé d'API. `data` est le contenu (JSON des messages) ;
/// il est vide dans les listes.
#[derive(Debug, Clone, Serialize)]
pub struct KbConversation {
    pub id: String,
    pub owner: String,
    pub agent_id: String,
    pub title: String,
    pub shared: bool,
    pub data: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn not_found(id: &str) -> DbError {
    DbError::NotFound { entity: "kb_conversation", id: id.to_owned() }
}

fn row(r: &SqliteRow) -> DbResult<KbConversation> {
    Ok(KbConversation {
        id: r.try_get("id")?,
        owner: r.try_get("owner")?,
        agent_id: r.try_get("agent_id")?,
        title: r.try_get("title")?,
        shared: r.try_get::<i64, _>("shared")? != 0,
        data: r.try_get("data")?,
        created_at: r.try_get("created_at")?,
        updated_at: r.try_get("updated_at")?,
    })
}

const LIST_COLUMNS: &str = "id, owner, agent_id, title, shared, '' AS data, created_at, updated_at";

impl Db {
    /// Les conversations de `owner` avec cet agent, la plus récente d'abord, sans leur contenu.
    pub async fn kb_conv_list(&self, owner: &str, agent_id: &str) -> DbResult<Vec<KbConversation>> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {LIST_COLUMNS} FROM kb_conversations WHERE owner = ? AND agent_id = ? ORDER BY updated_at DESC")))
            .bind(owner)
            .bind(agent_id)
            .fetch_all(self.pool())
            .await?;
        rows.iter().map(row).collect()
    }

    /// Une conversation, si elle appartient à `owner` ; sinon la même erreur que si elle n'existait pas.
    pub async fn kb_conv_get(&self, id: &str, owner: &str) -> DbResult<KbConversation> {
        let r = sqlx::query("SELECT * FROM kb_conversations WHERE id = ? AND owner = ?").bind(id).bind(owner).fetch_optional(self.pool()).await?;
        r.as_ref().map(row).transpose()?.ok_or_else(|| not_found(id))
    }

    /// Crée la conversation (ou met à jour la sienne si `id` est donné) ; les plus anciennes du membre pour cet agent
    /// au-delà de `KEEP_PER_AGENT` sont supprimées.
    pub async fn kb_conv_save(&self, owner: &str, agent_id: &str, id: Option<&str>, title: &str, data: &str) -> DbResult<KbConversation> {
        let now = Utc::now();
        let id = match id {
            Some(id) => {
                let res = sqlx::query("UPDATE kb_conversations SET title = ?, data = ?, updated_at = ? WHERE id = ? AND owner = ? AND agent_id = ?")
                    .bind(title)
                    .bind(data)
                    .bind(now)
                    .bind(id)
                    .bind(owner)
                    .bind(agent_id)
                    .execute(self.pool())
                    .await?;
                if res.rows_affected() == 0 {
                    return Err(not_found(id));
                }
                id.to_owned()
            }
            None => {
                let id = new_id();
                sqlx::query("INSERT INTO kb_conversations (id, owner, agent_id, title, data, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
                    .bind(&id)
                    .bind(owner)
                    .bind(agent_id)
                    .bind(title)
                    .bind(data)
                    .bind(now)
                    .bind(now)
                    .execute(self.pool())
                    .await?;
                id
            }
        };
        sqlx::query("DELETE FROM kb_conversations WHERE owner = ?1 AND agent_id = ?2 AND id NOT IN (SELECT id FROM kb_conversations WHERE owner = ?1 AND agent_id = ?2 ORDER BY updated_at DESC, id LIMIT ?3)")
            .bind(owner)
            .bind(agent_id)
            .bind(KEEP_PER_AGENT)
            .execute(self.pool())
            .await?;
        self.kb_conv_get(&id, owner).await
    }

    pub async fn kb_conv_delete(&self, id: &str, owner: &str) -> DbResult<()> {
        let res = sqlx::query("DELETE FROM kb_conversations WHERE id = ? AND owner = ?").bind(id).bind(owner).execute(self.pool()).await?;
        if res.rows_affected() == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    /// Partage (ou arrêt du partage) en lecture : réservé au propriétaire.
    pub async fn kb_conv_set_shared(&self, id: &str, owner: &str, shared: bool) -> DbResult<()> {
        let res = sqlx::query("UPDATE kb_conversations SET shared = ? WHERE id = ? AND owner = ?").bind(i64::from(shared)).bind(id).bind(owner).execute(self.pool()).await?;
        if res.rows_affected() == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    /// Les conversations partagées par d'autres membres avec cet agent, avec le nom de leur propriétaire.
    pub async fn kb_conv_shared_list(&self, viewer: &str, agent_id: &str) -> DbResult<Vec<(KbConversation, String)>> {
        let rows = sqlx::query("SELECT c.id, c.owner, c.agent_id, c.title, c.shared, '' AS data, c.created_at, c.updated_at, COALESCE(u.name, 'Membre') AS owner_name FROM kb_conversations c LEFT JOIN users u ON u.id = c.owner WHERE c.shared = 1 AND c.owner <> ? AND c.agent_id = ? ORDER BY c.updated_at DESC")
            .bind(viewer)
            .bind(agent_id)
            .fetch_all(self.pool())
            .await?;
        rows.iter().map(|r| Ok((row(r)?, r.try_get("owner_name")?))).collect()
    }

    /// Une conversation partagée par un autre membre ; sinon la même erreur que si elle n'existait pas.
    pub async fn kb_conv_get_shared(&self, id: &str, viewer: &str) -> DbResult<(KbConversation, String)> {
        let r = sqlx::query("SELECT c.*, COALESCE(u.name, 'Membre') AS owner_name FROM kb_conversations c LEFT JOIN users u ON u.id = c.owner WHERE c.id = ? AND c.shared = 1 AND c.owner <> ?").bind(id).bind(viewer).fetch_optional(self.pool()).await?;
        match r {
            Some(r) => Ok((row(&r)?, r.try_get("owner_name")?)),
            None => Err(not_found(id)),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Db, DbError};

    #[tokio::test]
    async fn a_conversation_belongs_to_its_owner() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let c = db.kb_conv_save("sara", "a1", None, "Question", "{\"msgs\":[]}").await?;
        assert!(matches!(db.kb_conv_get(&c.id, "amine").await, Err(DbError::NotFound { .. })));
        assert!(matches!(db.kb_conv_save("amine", "a1", Some(&c.id), "pris", "{}").await, Err(DbError::NotFound { .. })));
        assert!(matches!(db.kb_conv_delete(&c.id, "amine").await, Err(DbError::NotFound { .. })));
        assert!(matches!(db.kb_conv_set_shared(&c.id, "amine", true).await, Err(DbError::NotFound { .. })));
        assert!(db.kb_conv_list("amine", "a1").await?.is_empty());
        let still = db.kb_conv_get(&c.id, "sara").await?;
        assert_eq!((still.title.as_str(), still.data.as_str(), still.shared), ("Question", "{\"msgs\":[]}", false));
        // Mise à jour par la propriétaire : même identifiant, contenu remplacé.
        let updated = db.kb_conv_save("sara", "a1", Some(&c.id), "Autre titre", "{\"msgs\":[1]}").await?;
        assert_eq!((updated.id.as_str(), updated.title.as_str()), (c.id.as_str(), "Autre titre"));
        assert_eq!(db.kb_conv_list("sara", "a1").await?.len(), 1);
        assert!(db.kb_conv_list("sara", "a1").await?[0].data.is_empty(), "la liste ne porte pas le contenu");
        Ok(())
    }

    #[tokio::test]
    async fn saving_keeps_only_the_30_most_recent_per_owner_and_agent() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        for i in 0..33 {
            db.kb_conv_save("sara", "a1", None, &format!("c{i}"), "{}").await?;
        }
        db.kb_conv_save("sara", "a2", None, "autre agent", "{}").await?;
        db.kb_conv_save("amine", "a1", None, "autre membre", "{}").await?;
        let mine = db.kb_conv_list("sara", "a1").await?;
        assert_eq!(mine.len(), 30);
        assert!(mine.iter().all(|c| c.title != "c0" && c.title != "c1" && c.title != "c2"), "les plus anciennes sont sorties");
        assert_eq!(db.kb_conv_list("sara", "a2").await?.len(), 1);
        assert_eq!(db.kb_conv_list("amine", "a1").await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn sharing_exposes_a_conversation_read_only_to_others() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        let sara = db.user_create("sara@x.fr", "Sara", "editor", "h").await?;
        let c = db.kb_conv_save(&sara.id, "a1", None, "Revue", "{\"msgs\":[]}").await?;
        db.kb_conv_save(&sara.id, "a1", None, "Privée", "{}").await?;
        assert!(db.kb_conv_shared_list("amine", "a1").await?.is_empty());
        assert!(matches!(db.kb_conv_get_shared(&c.id, "amine").await, Err(DbError::NotFound { .. })));
        db.kb_conv_set_shared(&c.id, &sara.id, true).await?;
        let list = db.kb_conv_shared_list("amine", "a1").await?;
        assert_eq!((list.len(), list[0].0.title.as_str(), list[0].1.as_str()), (1, "Revue", "Sara"));
        assert!(db.kb_conv_shared_list("amine", "a2").await?.is_empty(), "par agent");
        assert!(db.kb_conv_shared_list(&sara.id, "a1").await?.is_empty(), "pas les siennes");
        let (got, name) = db.kb_conv_get_shared(&c.id, "amine").await?;
        assert_eq!((got.data.as_str(), name.as_str()), ("{\"msgs\":[]}", "Sara"));
        assert!(matches!(db.kb_conv_get_shared(&c.id, &sara.id).await, Err(DbError::NotFound { .. })), "le propriétaire lit par sa propre voie");
        db.kb_conv_set_shared(&c.id, &sara.id, false).await?;
        assert!(matches!(db.kb_conv_get_shared(&c.id, "amine").await, Err(DbError::NotFound { .. })));
        Ok(())
    }
}
