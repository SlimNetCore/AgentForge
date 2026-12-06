//! Comptes et sessions de l'espace d'équipe.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct User {
    pub id: String,
    pub email: String,
    pub name: String,
    /// `admin`, `editor`, `operator` ou `viewer`.
    pub role: String,
    pub disabled: bool,
    pub created_at: DateTime<Utc>,
}

fn from_row(r: &SqliteRow) -> DbResult<User> {
    Ok(User { id: r.try_get("id")?, email: r.try_get("email")?, name: r.try_get("name")?, role: r.try_get("role")?, disabled: r.try_get("disabled")?, created_at: r.try_get("created_at")? })
}

impl Db {
    pub async fn user_count(&self) -> DbResult<i64> {
        Ok(sqlx::query_scalar("SELECT COUNT(*) FROM users").fetch_one(self.pool()).await?)
    }

    /// Comptes actifs ayant ce rôle.
    pub async fn user_count_role(&self, role: &str) -> DbResult<i64> {
        Ok(sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role = ? AND disabled = 0").bind(role).fetch_one(self.pool()).await?)
    }

    /// Crée un compte. Une adresse déjà utilisée (sans tenir compte de la casse) est refusée par la base.
    pub async fn user_create(&self, email: &str, name: &str, role: &str, password_hash: &str) -> DbResult<User> {
        let id = new_id();
        sqlx::query("INSERT INTO users (id, email, name, role, password_hash, disabled, created_at) VALUES (?, ?, ?, ?, ?, 0, ?)")
            .bind(&id)
            .bind(email.trim())
            .bind(name.trim())
            .bind(role)
            .bind(password_hash)
            .bind(Utc::now())
            .execute(self.pool())
            .await?;
        self.user_get(&id).await
    }

    pub async fn user_get(&self, id: &str) -> DbResult<User> {
        let row = sqlx::query("SELECT * FROM users WHERE id = ?").bind(id).fetch_optional(self.pool()).await?;
        row.as_ref().map(from_row).transpose()?.ok_or_else(|| DbError::NotFound { entity: "user", id: id.to_owned() })
    }

    /// Le compte et l'empreinte de son mot de passe.
    pub async fn user_by_email(&self, email: &str) -> DbResult<Option<(User, String)>> {
        let row = sqlx::query("SELECT * FROM users WHERE email = ?").bind(email.trim()).fetch_optional(self.pool()).await?;
        row.map(|r| Ok((from_row(&r)?, r.try_get("password_hash")?))).transpose()
    }

    pub async fn user_password_hash(&self, id: &str) -> DbResult<String> {
        let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?").bind(id).fetch_optional(self.pool()).await?;
        hash.ok_or_else(|| DbError::NotFound { entity: "user", id: id.to_owned() })
    }

    pub async fn user_list(&self) -> DbResult<Vec<User>> {
        sqlx::query("SELECT * FROM users ORDER BY created_at").fetch_all(self.pool()).await?.iter().map(from_row).collect()
    }

    /// Modifie nom, rôle et état. Désactiver un compte ferme ses sessions.
    pub async fn user_update(&self, id: &str, name: &str, role: &str, disabled: bool) -> DbResult<User> {
        let res = sqlx::query("UPDATE users SET name = ?, role = ?, disabled = ? WHERE id = ?").bind(name.trim()).bind(role).bind(disabled).bind(id).execute(self.pool()).await?;
        if res.rows_affected() == 0 {
            return Err(DbError::NotFound { entity: "user", id: id.to_owned() });
        }
        if disabled {
            self.sessions_delete_for(id).await?;
        }
        self.user_get(id).await
    }

    /// Change le mot de passe et ferme toutes les sessions du compte.
    pub async fn user_set_password(&self, id: &str, password_hash: &str) -> DbResult<()> {
        let res = sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?").bind(password_hash).bind(id).execute(self.pool()).await?;
        if res.rows_affected() == 0 {
            return Err(DbError::NotFound { entity: "user", id: id.to_owned() });
        }
        self.sessions_delete_for(id).await
    }

    pub async fn session_create(&self, user_id: &str, token_hash: &str, expires_at: DateTime<Utc>) -> DbResult<()> {
        sqlx::query("INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?, ?, ?, ?)").bind(token_hash).bind(user_id).bind(Utc::now()).bind(expires_at).execute(self.pool()).await?;
        // Ménage au passage : les sessions expirées ne servent plus.
        sqlx::query("DELETE FROM sessions WHERE expires_at < ?").bind(Utc::now()).execute(self.pool()).await?;
        Ok(())
    }

    /// Le compte d'une session valide ; `None` si elle est inconnue, expirée, ou si le compte est désactivé.
    pub async fn session_user(&self, token_hash: &str) -> DbResult<Option<User>> {
        let row = sqlx::query("SELECT u.* FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token_hash = ? AND s.expires_at > ? AND u.disabled = 0")
            .bind(token_hash)
            .bind(Utc::now())
            .fetch_optional(self.pool())
            .await?;
        row.as_ref().map(from_row).transpose()
    }

    pub async fn session_delete(&self, token_hash: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM sessions WHERE token_hash = ?").bind(token_hash).execute(self.pool()).await?;
        Ok(())
    }

    pub async fn sessions_delete_for(&self, user_id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM sessions WHERE user_id = ?").bind(user_id).execute(self.pool()).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_email_is_used_once_whatever_its_case() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        let u = db.user_create("Amine@Exemple.dz", "Amine", "editor", "h").await?;
        assert_eq!((u.role.as_str(), u.disabled), ("editor", false));
        assert!(db.user_create("amine@exemple.dz", "Autre", "viewer", "h").await.is_err());
        assert_eq!(db.user_count().await?, 1);
        assert_eq!(db.user_by_email("AMINE@exemple.dz").await?.map(|(u, h)| (u.name, h)), Some(("Amine".into(), "h".into())));
        Ok(())
    }

    #[tokio::test]
    async fn a_session_ends_when_it_expires_or_the_account_is_disabled() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        let u = db.user_create("a@b.c", "A", "admin", "h").await?;
        db.session_create(&u.id, "live", Utc::now() + chrono::Duration::days(1)).await?;
        db.session_create(&u.id, "old", Utc::now() - chrono::Duration::minutes(1)).await?;
        assert_eq!(db.session_user("live").await?.map(|x| x.id), Some(u.id.clone()));
        assert!(db.session_user("old").await?.is_none());
        assert!(db.session_user("unknown").await?.is_none());
        db.user_update(&u.id, "A", "admin", true).await?;
        assert!(db.session_user("live").await?.is_none());
        assert_eq!(db.user_count_role("admin").await?, 0);
        Ok(())
    }

    #[tokio::test]
    async fn a_new_password_closes_open_sessions() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        let u = db.user_create("a@b.c", "A", "viewer", "h1").await?;
        db.session_create(&u.id, "t", Utc::now() + chrono::Duration::days(1)).await?;
        db.user_set_password(&u.id, "h2").await?;
        assert!(db.session_user("t").await?.is_none());
        assert_eq!(db.user_password_hash(&u.id).await?, "h2");
        Ok(())
    }

    #[tokio::test]
    async fn existing_rows_start_at_version_one() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        sqlx::query("INSERT INTO pipelines (id, name, description, enabled, trigger, created_at) VALUES ('p', 'P', '', 1, '{}', ?)").bind(Utc::now()).execute(db.pool()).await?;
        let v: i64 = sqlx::query_scalar("SELECT version FROM pipelines WHERE id = 'p'").fetch_one(db.pool()).await?;
        assert_eq!(v, 1);
        Ok(())
    }
}
