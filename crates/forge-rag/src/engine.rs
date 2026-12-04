//! Cycle de vie d'une base de connaissance : création, indexation incrémentale, recherche.

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use forge_core::models::{KnowledgeBase, KnowledgeScope};
use forge_core::secrets::SecretStore;
use forge_db::Db;
use serde::Serialize;
use ts_rs::TS;

use crate::chunk::chunk_document;
use crate::embed::EmbedderFactory;
use crate::error::{RagError, RagResult};
use crate::ingest::{content_hash, load_documents, KbSource};
use crate::store::{self, Hit};

/// Taille des lots envoyés au fournisseur d'embeddings.
const EMBED_BATCH: usize = 32;

#[derive(Debug, Clone, Default, Serialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct IndexReport {
    pub files_indexed: u32,
    pub files_unchanged: u32,
    pub files_removed: u32,
    pub chunks_added: u32,
    /// Fichiers non indexés, avec la raison.
    pub files_skipped: Vec<String>,
}

pub struct RagEngine {
    pub(crate) db: Db,
    secrets: SecretStore,
    factory: EmbedderFactory,
}

impl RagEngine {
    pub fn new(db: Db, secrets: SecretStore) -> Self {
        let factory = EmbedderFactory::new(secrets.clone());
        Self { db, secrets, factory }
    }

    pub fn factory_mut(&mut self) -> &mut EmbedderFactory {
        &mut self.factory
    }

    /// Crée la base ; la dimension des vecteurs est déduite d'un appel d'embedding de sonde.
    pub async fn create_knowledge_base(
        &self,
        name: &str,
        scope: KnowledgeScope,
        owner_id: Option<String>,
        source: &KbSource,
        embedding_spec: &str,
    ) -> RagResult<KnowledgeBase> {
        let embedder = self.factory.build(embedding_spec).await?;
        let probe = embedder.embed(&["dimension probe".to_owned()]).await?;
        let dim = probe.first().map_or(0, Vec::len);
        if dim == 0 {
            return Err(RagError::Embedding("embedding model returned an empty vector".into()));
        }
        let kb = self
            .db
            .create_knowledge_base(&KnowledgeBase {
                id: String::new(),
                name: name.to_owned(),
                scope,
                owner_id,
                source: serde_json::to_value(source)?,
                embedding_model: embedding_spec.to_owned(),
                dimension: i64::try_from(dim).unwrap_or(i64::MAX),
                created_at: Utc::now(),
            })
            .await?;
        if let Err(e) = store::create_vec_table(self.db.pool(), &kb.id, dim).await {
            // Pas de base orpheline sans table vectorielle.
            self.db.delete_knowledge_base(&kb.id).await?;
            return Err(e);
        }
        Ok(kb)
    }

    pub async fn delete_knowledge_base(&self, kb_id: &str) -> RagResult<()> {
        store::drop_vec_table(self.db.pool(), kb_id).await?;
        Ok(self.db.delete_knowledge_base(kb_id).await?)
    }

    /// Indexation incrémentale : seuls les fichiers nouveaux/modifiés sont ré-embeddés ;
    /// les fichiers disparus sont retirés. Reprenable après une erreur (les fichiers déjà
    /// traités ne sont pas refaits).
    pub async fn index(&self, kb_id: &str) -> RagResult<IndexReport> {
        let kb = self.db.get_knowledge_base(kb_id).await?;
        let source: KbSource = serde_json::from_value(kb.source.clone())?;
        let dim = usize::try_from(kb.dimension).unwrap_or(0);
        let embedder = self.factory.build(&kb.embedding_model).await?;
        let pool = self.db.pool();

        let (docs, skipped) = load_documents(&source, &self.secrets).await?;
        let known: HashMap<String, String> = store::file_hashes(pool, &kb.id).await?.into_iter().collect();
        let present: HashSet<&str> = docs.iter().map(|d| d.path.as_str()).collect();
        let mut report = IndexReport { files_skipped: skipped, ..IndexReport::default() };

        for path in known.keys().filter(|p| !present.contains(p.as_str())) {
            store::remove_file(pool, &kb.id, path).await?;
            report.files_removed += 1;
        }

        for doc in &docs {
            let hash = content_hash(&doc.content);
            if known.get(&doc.path) == Some(&hash) {
                report.files_unchanged += 1;
                continue;
            }
            let chunks = chunk_document(&doc.path, &doc.content);
            // Le chemin en préfixe aide la recherche (« où est défini X dans foo.rs »).
            let texts: Vec<String> = chunks.iter().map(|c| format!("{}\n{}", doc.path, c.content)).collect();
            let mut vectors = Vec::with_capacity(texts.len());
            for batch in texts.chunks(EMBED_BATCH) {
                let v = embedder.embed(batch).await?;
                if v.len() != batch.len() || v.iter().any(|x| x.len() != dim) {
                    return Err(RagError::Embedding(format!("unexpected embedding shape (expected dimension {dim})")));
                }
                vectors.extend(v);
            }
            store::replace_file(pool, &kb.id, &doc.path, &hash, &chunks, &vectors).await?;
            report.files_indexed += 1;
            report.chunks_added += u32::try_from(chunks.len()).unwrap_or(u32::MAX);
        }
        Ok(report)
    }

    /// Recherche sur plusieurs bases ; chaque base est interrogée avec son propre modèle d'embedding.
    pub async fn search(&self, kb_ids: &[String], query: &str, k: usize) -> RagResult<Vec<Hit>> {
        let mut hits = Vec::new();
        for id in kb_ids {
            let kb = self.db.get_knowledge_base(id).await?;
            let embedder = self.factory.build(&kb.embedding_model).await?;
            let q = embedder.embed(&[query.to_owned()]).await?;
            let Some(vector) = q.first() else { continue };
            hits.extend(store::search(self.db.pool(), &kb.id, vector, k).await?);
        }
        hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        hits.truncate(k);
        Ok(hits)
    }
}
