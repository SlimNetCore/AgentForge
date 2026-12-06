use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbResult};

/// Nombre d'entrées gardées ; les plus anciennes sortent.
pub const KEEP: i64 = 2000;

/// Une action à enregistrer.
#[derive(Debug, Clone)]
pub struct NewActivity {
    pub actor_id: Option<String>,
    pub actor_name: String,
    /// Nom de la commande (`pipeline_run`, `agent_update`, `login`…).
    pub kind: String,
    /// Nature de l'objet : `pipeline`, `agent`, `skill`, `knowledge`, `setting`, `member`, `task`, `other`.
    pub subject_type: String,
    pub subject_id: Option<String>,
    pub subject_name: String,
    /// Pipeline concerné, pour que les restrictions d'accès s'appliquent aussi au fil.
    pub pipeline_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActivityEntry {
    pub id: String,
    pub at: DateTime<Utc>,
    pub actor_id: Option<String>,
    pub actor_name: String,
    pub kind: String,
    pub subject_type: String,
    pub subject_id: Option<String>,
    pub subject_name: String,
    pub pipeline_id: Option<String>,
}

fn row(r: &SqliteRow) -> DbResult<ActivityEntry> {
    Ok(ActivityEntry {
        id: r.try_get("id")?,
        at: r.try_get("at")?,
        actor_id: r.try_get("actor_id")?,
        actor_name: r.try_get("actor_name")?,
        kind: r.try_get("kind")?,
        subject_type: r.try_get("subject_type")?,
        subject_id: r.try_get("subject_id")?,
        subject_name: r.try_get("subject_name")?,
        pipeline_id: r.try_get("pipeline_id")?,
    })
}

impl Db {
    pub async fn activity_add(&self, a: &NewActivity) -> DbResult<ActivityEntry> {
        let (id, at) = (new_id(), Utc::now());
        sqlx::query("INSERT INTO activity (id, at, actor_id, actor_name, kind, subject_type, subject_id, subject_name, pipeline_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(at)
            .bind(&a.actor_id)
            .bind(&a.actor_name)
            .bind(&a.kind)
            .bind(&a.subject_type)
            .bind(&a.subject_id)
            .bind(&a.subject_name)
            .bind(&a.pipeline_id)
            .execute(self.pool())
            .await?;
        sqlx::query("DELETE FROM activity WHERE seq <= (SELECT MAX(seq) FROM activity) - ?").bind(KEEP).execute(self.pool()).await?;
        Ok(ActivityEntry { id, at, actor_id: a.actor_id.clone(), actor_name: a.actor_name.clone(), kind: a.kind.clone(), subject_type: a.subject_type.clone(), subject_id: a.subject_id.clone(), subject_name: a.subject_name.clone(), pipeline_id: a.pipeline_id.clone() })
    }

    /// Les plus récentes d'abord ; `before` (identifiant d'une entrée) ne garde que ce qui est plus ancien.
    pub async fn activity_list(&self, limit: i64, before: Option<&str>) -> DbResult<Vec<ActivityEntry>> {
        let limit = limit.clamp(1, KEEP);
        let rows = match before {
            Some(id) => sqlx::query("SELECT * FROM activity WHERE seq < (SELECT seq FROM activity WHERE id = ?) ORDER BY seq DESC LIMIT ?").bind(id).bind(limit).fetch_all(self.pool()).await?,
            None => sqlx::query("SELECT * FROM activity ORDER BY seq DESC LIMIT ?").bind(limit).fetch_all(self.pool()).await?,
        };
        rows.iter().map(row).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::Db;

    use super::NewActivity;

    fn entry(n: usize) -> NewActivity {
        NewActivity { actor_id: Some("u1".into()), actor_name: "Sara".into(), kind: "pipeline_run".into(), subject_type: "pipeline".into(), subject_id: Some(format!("p{n}")), subject_name: format!("Pipeline {n}"), pipeline_id: Some(format!("p{n}")) }
    }

    #[tokio::test]
    async fn activity_keeps_the_2000_most_recent() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        for n in 0..2005 {
            db.activity_add(&entry(n)).await?;
        }
        let all = db.activity_list(5000, None).await?;
        assert_eq!(all.len(), 2000);
        assert_eq!(all[0].subject_name, "Pipeline 2004");
        assert_eq!(all[1999].subject_name, "Pipeline 5");
        Ok(())
    }

    #[tokio::test]
    async fn activity_lists_newest_first_and_pages_with_before() -> crate::DbResult<()> {
        let db = Db::open_in_memory().await?;
        for n in 0..5 {
            db.activity_add(&entry(n)).await?;
        }
        let first = db.activity_list(2, None).await?;
        assert_eq!(first.iter().map(|e| e.subject_name.as_str()).collect::<Vec<_>>(), ["Pipeline 4", "Pipeline 3"]);
        let next = db.activity_list(2, Some(&first[1].id)).await?;
        assert_eq!(next.iter().map(|e| e.subject_name.as_str()).collect::<Vec<_>>(), ["Pipeline 2", "Pipeline 1"]);
        assert!(db.activity_list(2, Some("inconnue")).await?.is_empty(), "entrée inconnue : rien après");
        Ok(())
    }
}
