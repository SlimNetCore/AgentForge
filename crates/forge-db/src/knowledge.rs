use chrono::Utc;
use forge_core::models::KnowledgeBase;
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use crate::{new_id, Db, DbError, DbResult};

fn from_row(r: &SqliteRow) -> DbResult<KnowledgeBase> {
    Ok(KnowledgeBase {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        scope: r.try_get::<String, _>("scope")?.parse()?,
        owner_id: r.try_get("owner_id")?,
        source: serde_json::from_str(&r.try_get::<String, _>("source")?)?,
        embedding_model: r.try_get("embedding_model")?,
        dimension: r.try_get("dimension")?,
        created_at: r.try_get("created_at")?,
    })
}

impl Db {
    pub async fn create_knowledge_base(&self, kb: &KnowledgeBase) -> DbResult<KnowledgeBase> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO knowledge_bases (id, name, scope, owner_id, source, embedding_model, dimension, \
             created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&kb.name)
        .bind(kb.scope.as_str())
        .bind(&kb.owner_id)
        .bind(serde_json::to_string(&kb.source)?)
        .bind(&kb.embedding_model)
        .bind(kb.dimension)
        .bind(Utc::now())
        .execute(self.pool())
        .await?;
        self.get_knowledge_base(&id).await
    }

    pub async fn get_knowledge_base(&self, id: &str) -> DbResult<KnowledgeBase> {
        let row = sqlx::query("SELECT * FROM knowledge_bases WHERE id = ?")
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or_else(|| DbError::NotFound { entity: "knowledge_base", id: id.to_owned() })?;
        from_row(&row)
    }

    pub async fn list_knowledge_bases(&self) -> DbResult<Vec<KnowledgeBase>> {
        sqlx::query("SELECT * FROM knowledge_bases ORDER BY created_at")
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(from_row)
            .collect()
    }

    /// Bases interrogeables par un agent : les siennes + celles des équipes (pipelines) dont il fait partie.
    pub async fn knowledge_bases_for_agent(&self, agent_id: &str) -> DbResult<Vec<KnowledgeBase>> {
        sqlx::query(
            "SELECT * FROM knowledge_bases \
             WHERE (scope = 'agent' AND owner_id = ?1) \
                OR (scope = 'team' AND owner_id IN (SELECT pipeline_id FROM pipeline_agents WHERE agent_id = ?1)) \
             ORDER BY created_at",
        )
        .bind(agent_id)
        .fetch_all(self.pool())
        .await?
        .iter()
        .map(from_row)
        .collect()
    }

    /// Supprime la base et ses chunks (cascade). La table vectorielle est supprimée par forge-rag.
    pub async fn delete_knowledge_base(&self, id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM knowledge_bases WHERE id = ?").bind(id).execute(self.pool()).await?;
        Ok(())
    }
}
