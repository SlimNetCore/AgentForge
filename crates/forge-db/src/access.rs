//! Invitations par lien, groupes de membres et restriction d'un pipeline à certains membres.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::users::User;
use crate::{new_id, Db, DbError, DbResult};

/// Invitation à rejoindre l'espace. Le jeton n'y figure jamais : la base n'en garde que l'empreinte.
#[derive(Debug, Clone, Serialize)]
pub struct Invitation {
    pub id: String,
    pub role: String,
    pub created_by: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub id: String,
    pub name: String,
}

/// Ce à quoi un pipeline restreint est ouvert : un membre ou un groupe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum Subject {
    User(String),
    Group(String),
}

/// Objets qui n'existent que dans un pipeline.
#[derive(Debug, Clone, Copy)]
pub enum PipelineChild {
    Task,
    Edge,
    Memory,
    Version,
}

fn invitation(r: &SqliteRow) -> DbResult<Invitation> {
    Ok(Invitation { id: r.try_get("id")?, role: r.try_get("role")?, created_by: r.try_get("created_by")?, created_at: r.try_get("created_at")?, expires_at: r.try_get("expires_at")?, used_at: r.try_get("used_at")?, revoked_at: r.try_get("revoked_at")? })
}

fn not_found(entity: &'static str, id: &str) -> DbError {
    DbError::NotFound { entity, id: id.to_owned() }
}

impl Db {
    /// Enregistre une invitation dont le jeton (aléatoire, rendu une seule fois par l'appelant) a pour empreinte `token_hash`.
    pub async fn invitation_create(&self, role: &str, created_by: Option<&str>, expires_at: DateTime<Utc>, token_hash: &str) -> DbResult<Invitation> {
        let id = new_id();
        sqlx::query("INSERT INTO invitations (id, token_hash, role, created_by, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(token_hash)
            .bind(role)
            .bind(created_by)
            .bind(Utc::now())
            .bind(expires_at)
            .execute(self.pool())
            .await?;
        let row = sqlx::query("SELECT * FROM invitations WHERE id = ?").bind(&id).fetch_one(self.pool()).await?;
        invitation(&row)
    }

    /// L'invitation, si elle est encore utilisable (ni utilisée, ni révoquée, ni expirée).
    pub async fn invitation_get_valid(&self, token_hash: &str) -> DbResult<Option<Invitation>> {
        let row = sqlx::query("SELECT * FROM invitations WHERE token_hash = ? AND used_at IS NULL AND revoked_at IS NULL AND expires_at > ?").bind(token_hash).bind(Utc::now()).fetch_optional(self.pool()).await?;
        row.as_ref().map(invitation).transpose()
    }

    /// Consomme l'invitation ET crée le compte dans une même transaction : si le compte ne peut pas être créé
    /// (adresse déjà prise), l'invitation reste valable. `NotFound` pour une invitation inconnue, expirée, révoquée
    /// ou déjà utilisée — sans distinction.
    pub async fn invitation_redeem(&self, token_hash: &str, email: &str, name: &str, password_hash: &str) -> DbResult<User> {
        let mut tx = self.pool().begin().await?;
        let role: Option<String> = sqlx::query_scalar("UPDATE invitations SET used_at = ? WHERE token_hash = ? AND used_at IS NULL AND revoked_at IS NULL AND expires_at > ? RETURNING role")
            .bind(Utc::now())
            .bind(token_hash)
            .bind(Utc::now())
            .fetch_optional(&mut *tx)
            .await?;
        let role = role.ok_or_else(|| not_found("invitation", ""))?;
        let id = new_id();
        sqlx::query("INSERT INTO users (id, email, name, role, password_hash, disabled, created_at) VALUES (?, ?, ?, ?, ?, 0, ?)")
            .bind(&id)
            .bind(email.trim())
            .bind(name.trim())
            .bind(&role)
            .bind(password_hash)
            .bind(Utc::now())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.user_get(&id).await
    }

    /// Toutes les invitations, la plus récente d'abord, avec leur état.
    pub async fn invitation_list(&self) -> DbResult<Vec<Invitation>> {
        sqlx::query("SELECT * FROM invitations ORDER BY created_at DESC").fetch_all(self.pool()).await?.iter().map(invitation).collect()
    }

    pub async fn invitation_revoke(&self, id: &str) -> DbResult<()> {
        let done = sqlx::query("UPDATE invitations SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL").bind(Utc::now()).bind(id).execute(self.pool()).await?;
        if done.rows_affected() == 0 {
            return Err(not_found("invitation", id));
        }
        Ok(())
    }

    pub async fn group_create(&self, name: &str) -> DbResult<Group> {
        let (id, name) = (new_id(), name.trim().to_owned());
        sqlx::query("INSERT INTO member_groups (id, name) VALUES (?, ?)").bind(&id).bind(&name).execute(self.pool()).await?;
        Ok(Group { id, name })
    }

    /// Les groupes avec les identifiants de leurs membres, par nom.
    pub async fn group_list(&self) -> DbResult<Vec<(Group, Vec<String>)>> {
        let groups = sqlx::query("SELECT id, name FROM member_groups ORDER BY name COLLATE NOCASE").fetch_all(self.pool()).await?;
        let members = sqlx::query("SELECT group_id, user_id FROM group_members ORDER BY user_id").fetch_all(self.pool()).await?;
        groups
            .iter()
            .map(|g| {
                let id: String = g.try_get("id")?;
                let of: Vec<String> = members.iter().filter(|m| m.try_get::<String, _>("group_id").is_ok_and(|x| x == id)).filter_map(|m| m.try_get("user_id").ok()).collect();
                Ok((Group { id, name: g.try_get("name")? }, of))
            })
            .collect()
    }

    /// Supprime le groupe, ses appartenances et les accès qu'il donnait.
    pub async fn group_delete(&self, id: &str) -> DbResult<()> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM pipeline_access WHERE subject_type = 'group' AND subject_id = ?").bind(id).execute(&mut *tx).await?;
        let done = sqlx::query("DELETE FROM member_groups WHERE id = ?").bind(id).execute(&mut *tx).await?;
        if done.rows_affected() == 0 {
            return Err(not_found("group", id));
        }
        tx.commit().await?;
        Ok(())
    }

    /// Remplace les membres du groupe.
    pub async fn group_set_members(&self, id: &str, user_ids: &[String]) -> DbResult<()> {
        let mut tx = self.pool().begin().await?;
        if sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM member_groups WHERE id = ?").bind(id).fetch_one(&mut *tx).await? == 0 {
            return Err(not_found("group", id));
        }
        sqlx::query("DELETE FROM group_members WHERE group_id = ?").bind(id).execute(&mut *tx).await?;
        for user in user_ids {
            sqlx::query("INSERT OR IGNORE INTO group_members (group_id, user_id) VALUES (?, ?)").bind(id).bind(user).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Remplace ce à quoi le pipeline est ouvert ; une liste vide le rouvre à tous.
    pub async fn pipeline_access_set(&self, pipeline_id: &str, subjects: &[Subject]) -> DbResult<()> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM pipeline_access WHERE pipeline_id = ?").bind(pipeline_id).execute(&mut *tx).await?;
        for s in subjects {
            let (kind, id) = match s {
                Subject::User(id) => ("user", id),
                Subject::Group(id) => ("group", id),
            };
            sqlx::query("INSERT OR IGNORE INTO pipeline_access (pipeline_id, subject_type, subject_id) VALUES (?, ?, ?)").bind(pipeline_id).bind(kind).bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn pipeline_access_get(&self, pipeline_id: &str) -> DbResult<Vec<Subject>> {
        let rows = sqlx::query("SELECT subject_type, subject_id FROM pipeline_access WHERE pipeline_id = ? ORDER BY subject_type, subject_id").bind(pipeline_id).fetch_all(self.pool()).await?;
        rows.iter()
            .map(|r| {
                let id: String = r.try_get("subject_id")?;
                Ok(if r.try_get::<String, _>("subject_type")? == "group" { Subject::Group(id) } else { Subject::User(id) })
            })
            .collect()
    }

    /// Les pipelines que des lignes restreignent (pour filtrer des listes sans une requête par pipeline).
    pub async fn restricted_pipelines(&self) -> DbResult<Vec<String>> {
        Ok(sqlx::query_scalar("SELECT DISTINCT pipeline_id FROM pipeline_access").fetch_all(self.pool()).await?)
    }

    /// Pipeline auquel appartient l'objet, pour décider d'un accès depuis l'identifiant d'un objet qui en dépend.
    /// `None` : objet inconnu ou sans pipeline.
    pub async fn pipeline_of(&self, kind: PipelineChild, id: &str) -> DbResult<Option<String>> {
        let sql = match kind {
            PipelineChild::Task => "SELECT pipeline_id FROM tasks WHERE id = ?",
            PipelineChild::Edge => "SELECT pipeline_id FROM pipeline_edges WHERE id = ?",
            PipelineChild::Memory => "SELECT pipeline_id FROM pipeline_memories WHERE id = ?",
            PipelineChild::Version => "SELECT entity_id FROM versions WHERE id = ? AND entity_type = 'pipeline'",
        };
        Ok(sqlx::query_scalar::<_, Option<String>>(sql).bind(id).fetch_optional(self.pool()).await?.flatten())
    }

    /// Aucune ligne : vrai. Sinon, l'utilisateur est listé, ou membre d'un groupe listé.
    pub async fn pipeline_visible_to(&self, pipeline_id: &str, user_id: &str) -> DbResult<bool> {
        let n: i64 = sqlx::query_scalar(
            "SELECT CASE WHEN NOT EXISTS (SELECT 1 FROM pipeline_access WHERE pipeline_id = ?1) THEN 1
                         WHEN EXISTS (SELECT 1 FROM pipeline_access WHERE pipeline_id = ?1 AND subject_type = 'user' AND subject_id = ?2) THEN 1
                         WHEN EXISTS (SELECT 1 FROM pipeline_access a JOIN group_members m ON a.subject_type = 'group' AND m.group_id = a.subject_id WHERE a.pipeline_id = ?1 AND m.user_id = ?2) THEN 1
                         ELSE 0 END",
        )
        .bind(pipeline_id)
        .bind(user_id)
        .fetch_one(self.pool())
        .await?;
        Ok(n == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Db, DbError, DbResult};
    use chrono::{Duration, Utc};

    async fn invited(db: &Db, hash: &str, hours: i64) -> DbResult<Invitation> {
        db.invitation_create("editor", None, Utc::now() + Duration::hours(hours), hash).await
    }

    #[tokio::test]
    async fn an_invitation_creates_one_account_once() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        invited(&db, "h1", 1).await?;
        assert!(db.invitation_get_valid("h1").await?.is_some());
        let user = db.invitation_redeem("h1", "sara@x.fr", "Sara", "pw").await?;
        assert_eq!((user.role.as_str(), user.name.as_str()), ("editor", "Sara"));
        assert!(db.invitation_get_valid("h1").await?.is_none());
        assert!(matches!(db.invitation_redeem("h1", "autre@x.fr", "Autre", "pw").await, Err(DbError::NotFound { .. })));
        assert_eq!(db.user_count().await?, 1);
        Ok(())
    }

    #[tokio::test]
    async fn two_simultaneous_redemptions_make_one_account() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        invited(&db, "h1", 1).await?;
        let (a, b) = tokio::join!(db.invitation_redeem("h1", "a@x.fr", "A", "pw"), db.invitation_redeem("h1", "b@x.fr", "B", "pw"));
        assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1);
        assert_eq!(db.user_count().await?, 1);
        Ok(())
    }

    #[tokio::test]
    async fn an_expired_or_revoked_invitation_is_not_valid() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        invited(&db, "old", -1).await?;
        let revoked = invited(&db, "rev", 1).await?;
        db.invitation_revoke(&revoked.id).await?;
        for hash in ["old", "rev", "inconnu"] {
            assert!(db.invitation_get_valid(hash).await?.is_none(), "{hash}");
            assert!(matches!(db.invitation_redeem(hash, "a@x.fr", "A", "pw").await, Err(DbError::NotFound { .. })), "{hash}");
        }
        assert_eq!(db.user_count().await?, 0);
        // Les invitations révoquées ou expirées restent listées avec leur état, pour que l'administrateur s'y retrouve.
        assert_eq!(db.invitation_list().await?.len(), 2);
        Ok(())
    }

    #[tokio::test]
    async fn a_taken_email_keeps_the_invitation_valid() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        db.user_create("sara@x.fr", "Sara", "admin", "pw").await?;
        invited(&db, "h1", 1).await?;
        assert!(db.invitation_redeem("h1", "SARA@x.fr", "Autre", "pw").await.is_err());
        assert!(db.invitation_get_valid("h1").await?.is_some(), "rien n'a été consommé");
        db.invitation_redeem("h1", "amine@x.fr", "Amine", "pw").await?;
        Ok(())
    }

    #[tokio::test]
    async fn groups_hold_members_and_replace_them() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        let (a, b) = (db.user_create("a@x.fr", "A", "editor", "pw").await?, db.user_create("b@x.fr", "B", "editor", "pw").await?);
        let g = db.group_create("Support").await?;
        db.group_set_members(&g.id, &[a.id.clone(), b.id.clone()]).await?;
        assert_eq!(db.group_list().await?[0].1.len(), 2);
        db.group_set_members(&g.id, std::slice::from_ref(&b.id)).await?;
        assert_eq!(db.group_list().await?[0].1, vec![b.id.clone()]);
        assert!(db.group_create("support").await.is_err(), "un nom par groupe, sans tenir compte de la casse");
        db.group_delete(&g.id).await?;
        assert!(db.group_list().await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn pipeline_visibility_follows_users_and_groups() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        let (a, b, c) = (db.user_create("a@x.fr", "A", "editor", "pw").await?, db.user_create("b@x.fr", "B", "editor", "pw").await?, db.user_create("c@x.fr", "C", "editor", "pw").await?);
        assert!(db.pipeline_visible_to("p1", &c.id).await?, "aucune ligne : visible de tous");
        let g = db.group_create("Support").await?;
        db.group_set_members(&g.id, std::slice::from_ref(&b.id)).await?;
        db.pipeline_access_set("p1", &[Subject::User(a.id.clone()), Subject::Group(g.id.clone())]).await?;
        assert!(db.pipeline_visible_to("p1", &a.id).await?);
        assert!(db.pipeline_visible_to("p1", &b.id).await?, "par son groupe");
        assert!(!db.pipeline_visible_to("p1", &c.id).await?);
        assert!(db.pipeline_visible_to("p2", &c.id).await?, "un autre pipeline reste ouvert");
        assert_eq!(db.pipeline_access_get("p1").await?.len(), 2);
        // Supprimer le groupe retire son accès (et ne rouvre pas le pipeline : l'utilisateur listé reste seul).
        db.group_delete(&g.id).await?;
        assert!(!db.pipeline_visible_to("p1", &b.id).await?);
        db.pipeline_access_set("p1", &[]).await?;
        assert!(db.pipeline_visible_to("p1", &c.id).await?, "sans restriction, visible de tous");
        Ok(())
    }
}
