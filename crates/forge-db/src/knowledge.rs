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

    /// Bases interrogeables par un agent : les siennes, celles des équipes (pipelines) dont il fait
    /// partie et celles qui lui ont été attribuées explicitement.
    pub async fn knowledge_bases_for_agent(&self, agent_id: &str) -> DbResult<Vec<KnowledgeBase>> {
        sqlx::query(
            "SELECT * FROM knowledge_bases \
             WHERE (scope = 'agent' AND owner_id = ?1) \
                OR (scope = 'team' AND owner_id IN (SELECT pipeline_id FROM pipeline_agents WHERE agent_id = ?1)) \
                OR id IN (SELECT kb_id FROM kb_agents WHERE agent_id = ?1) \
             ORDER BY created_at",
        )
        .bind(agent_id)
        .fetch_all(self.pool())
        .await?
        .iter()
        .map(from_row)
        .collect()
    }

    /// Nombre de fichiers et d'extraits indexés dans la base.
    pub async fn kb_stats(&self, kb_id: &str) -> DbResult<(i64, i64)> {
        let files: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_files WHERE kb_id = ?").bind(kb_id).fetch_one(self.pool()).await?;
        let chunks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chunks WHERE kb_id = ?").bind(kb_id).fetch_one(self.pool()).await?;
        Ok((files, chunks))
    }

    /// Agents auxquels la base a été attribuée explicitement.
    pub async fn kb_agent_ids(&self, kb_id: &str) -> DbResult<Vec<String>> {
        Ok(sqlx::query_scalar("SELECT agent_id FROM kb_agents WHERE kb_id = ? ORDER BY agent_id").bind(kb_id).fetch_all(self.pool()).await?)
    }

    /// Attributions de toutes les bases : `(kb_id, agent_id)`.
    pub async fn kb_agent_links(&self) -> DbResult<Vec<(String, String)>> {
        let rows = sqlx::query("SELECT kb_id, agent_id FROM kb_agents ORDER BY kb_id, agent_id").fetch_all(self.pool()).await?;
        rows.iter().map(|r| Ok((r.try_get("kb_id")?, r.try_get("agent_id")?))).collect()
    }

    /// Remplace la liste des agents auxquels la base est attribuée.
    pub async fn set_kb_agents(&self, kb_id: &str, agent_ids: &[String]) -> DbResult<()> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM kb_agents WHERE kb_id = ?").bind(kb_id).execute(&mut *tx).await?;
        for agent in agent_ids {
            sqlx::query("INSERT OR IGNORE INTO kb_agents (kb_id, agent_id) VALUES (?, ?)").bind(kb_id).bind(agent).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Renomme la base et change sa source ; `embedding` (modèle, dimension) n'est donné que s'il change,
    /// auquel cas les extraits et fichiers suivis sont retirés (à ré-indexer avec le nouveau modèle).
    pub async fn update_knowledge_base(&self, id: &str, name: &str, source: &serde_json::Value, embedding: Option<(&str, i64)>) -> DbResult<KnowledgeBase> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("UPDATE knowledge_bases SET name = ?, source = ? WHERE id = ?").bind(name).bind(source.to_string()).bind(id).execute(&mut *tx).await?;
        if let Some((model, dim)) = embedding {
            sqlx::query("UPDATE knowledge_bases SET embedding_model = ?, dimension = ? WHERE id = ?").bind(model).bind(dim).bind(id).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM chunks WHERE kb_id = ?").bind(id).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM kb_files WHERE kb_id = ?").bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        self.get_knowledge_base(id).await
    }

    /// Supprime la base et ses chunks (cascade). La table vectorielle est supprimée par forge-rag.
    pub async fn delete_knowledge_base(&self, id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM knowledge_bases WHERE id = ?").bind(id).execute(self.pool()).await?;
        Ok(())
    }
}
