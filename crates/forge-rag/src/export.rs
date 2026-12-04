//! Extraction d'une application autonome : une base neuve qui ne contient que les agents choisis
//! et leurs bases de connaissance (extraits, vecteurs, index plein texte).
//!
//! La copie se fait par liste blanche : rien d'autre ne quitte la base d'origine (ni réglages,
//! ni historique d'exécutions, ni mémoire des agents, ni autres agents).

use std::path::Path;

use forge_db::Db;
use sqlx::Connection;

use crate::error::{RagError, RagResult};
use crate::store;

#[derive(Debug, Clone, Default)]
pub struct ExportStats {
    pub agents: usize,
    pub knowledge_bases: usize,
    pub files: i64,
    pub chunks: i64,
}

/// Crée `dest_path` (qui ne doit pas exister) à partir de la base `src` ouverte sur `src_path`.
pub async fn export_database(src: &Db, src_path: &Path, dest_path: &Path, agent_ids: &[String]) -> RagResult<ExportStats> {
    if agent_ids.is_empty() {
        return Err(RagError::Source("aucun agent à exporter".into()));
    }
    if dest_path.exists() {
        return Err(RagError::Source(format!("le fichier existe déjà : {}", dest_path.display())));
    }
    // Bases accessibles à chaque agent (propriétaire, équipe ou attribution) : dans l'export, l'accès
    // devient une attribution explicite, puisque les pipelines ne sont pas copiés.
    let mut links: Vec<(String, String)> = Vec::new();
    let mut kbs = Vec::new();
    for agent in agent_ids {
        src.get_agent(agent).await?;
        for kb in src.knowledge_bases_for_agent(agent).await? {
            links.push((kb.id.clone(), agent.clone()));
            if !kbs.iter().any(|k: &forge_core::models::KnowledgeBase| k.id == kb.id) {
                kbs.push(kb);
            }
        }
    }
    let agents_json = serde_json::to_string(agent_ids)?;
    let kbs_json = serde_json::to_string(&kbs.iter().map(|k| k.id.as_str()).collect::<Vec<_>>())?;

    let dest = Db::open(dest_path).await?;
    for kb in &kbs {
        store::create_vec_table(dest.pool(), &kb.id, usize::try_from(kb.dimension).unwrap_or(0)).await?;
    }
    let mut stats = ExportStats { agents: agent_ids.len(), knowledge_bases: kbs.len(), ..ExportStats::default() };
    {
        // `ATTACH` vaut pour une connexion : toute la copie passe par celle-ci.
        let mut conn = dest.pool().acquire().await?;
        sqlx::query("ATTACH DATABASE ? AS src").bind(src_path.to_string_lossy().as_ref()).execute(&mut *conn).await?;
        let copied = async {
            let mut tx = conn.begin().await?;
            sqlx::query("INSERT INTO agents SELECT * FROM src.agents WHERE id IN (SELECT value FROM json_each(?))").bind(&agents_json).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO knowledge_bases SELECT * FROM src.knowledge_bases WHERE id IN (SELECT value FROM json_each(?))").bind(&kbs_json).execute(&mut *tx).await?;
            // Plus de propriétaire ni d'équipe dans l'export ; l'e-mail d'un compte Confluence n'est pas emporté.
            sqlx::query(
                "UPDATE knowledge_bases SET scope = 'team', owner_id = NULL, \
                 source = CASE WHEN json_extract(source, '$.type') = 'confluence' THEN json_set(source, '$.email', '') ELSE source END",
            )
            .execute(&mut *tx)
            .await?;
            for (kb, agent) in &links {
                sqlx::query("INSERT OR IGNORE INTO kb_agents (kb_id, agent_id) VALUES (?, ?)").bind(kb).bind(agent).execute(&mut *tx).await?;
            }
            stats.files = i64::try_from(
                sqlx::query("INSERT INTO kb_files SELECT * FROM src.kb_files WHERE kb_id IN (SELECT value FROM json_each(?))").bind(&kbs_json).execute(&mut *tx).await?.rows_affected(),
            )
            .unwrap_or(i64::MAX);
            // Les déclencheurs remplissent l'index plein texte au passage.
            stats.chunks = i64::try_from(
                sqlx::query("INSERT INTO chunks SELECT * FROM src.chunks WHERE kb_id IN (SELECT value FROM json_each(?))").bind(&kbs_json).execute(&mut *tx).await?.rows_affected(),
            )
            .unwrap_or(i64::MAX);
            for kb in &kbs {
                store::copy_vectors_from_attached(&mut tx, &kb.id, "src").await?;
            }
            tx.commit().await?;
            Ok::<_, RagError>(())
        }
        .await;
        let detached = sqlx::query("DETACH DATABASE src").execute(&mut *conn).await;
        copied?;
        detached?;
        // Un seul fichier à livrer : le journal est replié dans la base.
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&mut *conn).await?;
    }
    dest.pool().close().await;
    Ok(stats)
}
