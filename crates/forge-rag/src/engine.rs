//! Cycle de vie d'une base de connaissance : création, indexation incrémentale, recherche.
//!
//! L'indexation est une chaîne en flux, pensée pour de très grands corpus :
//! 1. parcours parallèle du dossier, sans lire les fichiers ;
//! 2. les fichiers dont la taille et la date n'ont pas changé sont écartés sans être ouverts ;
//! 3. lecture, extraction (PDF, OCR) et découpage sur tous les cœurs ;
//! 4. embeddings par lots regroupant plusieurs fichiers, plusieurs requêtes à la fois ;
//! 5. écriture par lots : une transaction pour des centaines de fichiers.
//!
//! La mémoire reste bornée (seuls les lots en cours sont chargés) et chaque lot validé est acquis :
//! une indexation interrompue reprend là où elle s'est arrêtée.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::Utc;
use forge_core::models::{KnowledgeBase, KnowledgeScope};
use forge_core::secrets::SecretStore;
use forge_db::Db;
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;
use ts_rs::TS;

use crate::chunk::{chunk_document, Chunk};
use crate::embed::{Embedder, EmbedderFactory};
use crate::error::{RagError, RagResult};
use crate::ingest::{content_hash, list_files, load_documents, read_file, FileEntry, KbSource, Read, SourceDoc};
use crate::store::{self, FileWrite, Hit, Known};

/// Textes par requête d'embedding.
const EMBED_BATCH: usize = 96;
/// Requêtes d'embedding simultanées.
const EMBED_CONCURRENCY: usize = 4;
/// Un lot est embarqué puis écrit dès qu'il atteint ce nombre d'extraits…
const GROUP_CHUNKS: usize = 1536;
/// … ou ce nombre de fichiers.
const GROUP_FILES: usize = 1000;
/// Tentatives par requête d'embedding (limites de débit, coupures réseau).
const EMBED_ATTEMPTS: u32 = 4;
/// Fichiers cités nommément dans le rapport ; au-delà, seul le nombre est donné.
const MAX_REPORTED: usize = 200;
/// Délai minimal entre deux messages de progression.
const PROGRESS_EVERY: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Default, Serialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct IndexReport {
    pub files_indexed: u32,
    pub files_unchanged: u32,
    pub files_removed: u32,
    pub chunks_added: u32,
    /// Fichiers non indexés, avec la raison (les `MAX_REPORTED` premiers).
    pub files_skipped: Vec<String>,
    /// PDF sans texte exploitable, lus par reconnaissance optique (OCR).
    pub files_ocr: Vec<String>,
    /// Durée de l'indexation, en secondes.
    pub seconds: f64,
    /// Vrai si l'indexation a été arrêtée avant la fin (ce qui est fait reste acquis).
    pub cancelled: bool,
}

/// Avancement d'une indexation, envoyé à l'interface.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct IndexProgress {
    /// `scan` (parcours du dossier), `index` (lecture, embeddings, écriture) ou `done`.
    pub phase: String,
    /// Fichiers trouvés dans la source.
    pub files_total: u32,
    /// Fichiers traités (indexés, inchangés ou ignorés).
    pub files_done: u32,
    pub files_indexed: u32,
    pub chunks_added: u32,
    pub files_per_second: f64,
}

pub struct RagEngine {
    pub(crate) db: Db,
    secrets: SecretStore,
    factory: EmbedderFactory,
    /// Bases dont l'indexation en cours doit s'arrêter.
    cancelled: Mutex<HashSet<String>>,
}

/// Travail à faire pour un document.
enum Work {
    File(FileEntry),
    /// Document déjà en mémoire (page Confluence).
    Inline(SourceDoc),
}

/// Document lu et découpé, prêt pour les embeddings.
struct Prepared {
    path: String,
    hash: String,
    size: Option<i64>,
    mtime: Option<i64>,
    chunks: Vec<Chunk>,
    ocr: bool,
    existed: bool,
}

enum Outcome {
    Ready(Prepared),
    /// Contenu identique malgré une date ou une taille différente : seule la fiche du fichier est rafraîchie.
    Same { path: String, size: Option<i64>, mtime: Option<i64> },
    Skipped(Option<String>),
}

/// Lecture, empreinte et découpage d'un document (code bloquant, exécuté hors de la boucle asynchrone).
fn prepare(work: Work, known: Option<Known>) -> Outcome {
    let (path, content, ocr, size, mtime) = match work {
        Work::File(entry) => match read_file(&entry) {
            Read::Text { content, ocr } => (entry.rel, content, ocr, i64::try_from(entry.size).ok(), Some(entry.mtime).filter(|m| *m != 0)),
            Read::Skip(reason) => return Outcome::Skipped(reason),
        },
        Work::Inline(doc) => (doc.path, doc.content, false, None, None),
    };
    let hash = content_hash(&content);
    if known.as_ref().is_some_and(|k| k.hash == hash) {
        return Outcome::Same { path, size, mtime };
    }
    let chunks = chunk_document(&path, &content);
    Outcome::Ready(Prepared { path, hash, size, mtime, chunks, ocr, existed: known.is_some() })
}

async fn embed_with_retry(embedder: &dyn Embedder, batch: &[String], dim: usize) -> RagResult<Vec<Vec<f32>>> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match embedder.embed(batch).await {
            Ok(v) if v.len() == batch.len() && v.iter().all(|x| x.len() == dim) => return Ok(v),
            Ok(_) => return Err(RagError::Embedding(format!("unexpected embedding shape (expected dimension {dim})"))),
            Err(e) if attempt < EMBED_ATTEMPTS => {
                let wait = Duration::from_millis(500 * 2u64.pow(attempt - 1));
                tracing::warn!(error = %e, attempt, "embedding request failed; retrying");
                tokio::time::sleep(wait).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Lectures de fichiers simultanées. Ouvrir un fichier est surtout de l'attente (disque, antivirus,
/// partage réseau) : on en lance plus qu'il n'y a de cœurs. La meilleure valeur dépend du stockage —
/// les mesures sur un même poste varient du simple au double — d'où le réglage `FORGE_RAG_READERS`
/// (moins sur un disque dur mécanique, où les lectures concurrentes se gênent ; plus sur un partage réseau).
fn reader_count() -> usize {
    let cores = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    std::env::var("FORGE_RAG_READERS").ok().and_then(|v| v.parse::<usize>().ok()).filter(|n| *n > 0).unwrap_or(cores * 4).clamp(1, 128)
}

fn push_capped(list: &mut Vec<String>, overflow: &mut usize, item: String) {
    if list.len() < MAX_REPORTED {
        list.push(item);
    } else {
        *overflow += 1;
    }
}

impl RagEngine {
    pub fn new(db: Db, secrets: SecretStore) -> Self {
        let factory = EmbedderFactory::new(secrets.clone());
        Self { db, secrets, factory, cancelled: Mutex::new(HashSet::new()) }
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

    /// Modifie une base existante : nom, source, et modèle d'embedding. Changer de modèle vide l'index
    /// (les vecteurs ne sont plus comparables) : la base est à ré-indexer ensuite.
    pub async fn update_knowledge_base(&self, kb_id: &str, name: &str, source: &KbSource, embedding_spec: &str) -> RagResult<KnowledgeBase> {
        let current = self.db.get_knowledge_base(kb_id).await?;
        let source_json = serde_json::to_value(source)?;
        if current.embedding_model == embedding_spec {
            return Ok(self.db.update_knowledge_base(kb_id, name, &source_json, None).await?);
        }
        let embedder = self.factory.build(embedding_spec).await?;
        let probe = embedder.embed(&["dimension probe".to_owned()]).await?;
        let dim = probe.first().map_or(0, Vec::len);
        if dim == 0 {
            return Err(RagError::Embedding("embedding model returned an empty vector".into()));
        }
        store::drop_vec_table(self.db.pool(), kb_id).await?;
        store::create_vec_table(self.db.pool(), kb_id, dim).await?;
        Ok(self.db.update_knowledge_base(kb_id, name, &source_json, Some((embedding_spec, i64::try_from(dim).unwrap_or(i64::MAX)))).await?)
    }

    pub async fn delete_knowledge_base(&self, kb_id: &str) -> RagResult<()> {
        store::drop_vec_table(self.db.pool(), kb_id).await?;
        Ok(self.db.delete_knowledge_base(kb_id).await?)
    }

    /// Demande l'arrêt de l'indexation en cours de cette base (prise en compte entre deux lots).
    pub fn cancel_index(&self, kb_id: &str) {
        self.cancelled.lock().unwrap_or_else(PoisonError::into_inner).insert(kb_id.to_owned());
    }

    fn is_cancelled(&self, kb_id: &str) -> bool {
        self.cancelled.lock().unwrap_or_else(PoisonError::into_inner).contains(kb_id)
    }

    /// Service de transcription audio/vidéo d'après les réglages (`transcription`) et la clé (`transcription_api_key`).
    async fn configure_media(&self) {
        let cfg = self.db.get_setting("transcription").await.ok().flatten();
        let field = |k: &str| cfg.as_ref().and_then(|c| c.get(k)).and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let media = match (field("base_url"), field("model")) {
            (Some(base_url), Some(model)) => Some(crate::media::MediaConfig { base_url, model, api_key: self.secrets.get("transcription_api_key").await.ok().filter(|k| !k.is_empty()) }),
            _ => None,
        };
        crate::media::set_config(media);
    }

    /// Indexation incrémentale, sans suivi de progression.
    pub async fn index(&self, kb_id: &str) -> RagResult<IndexReport> {
        self.index_with(kb_id, None).await
    }

    /// Indexation incrémentale : seuls les fichiers nouveaux ou modifiés sont lus et ré-embeddés ;
    /// les fichiers disparus sont retirés. Reprenable après une erreur ou un arrêt.
    pub async fn index_with(&self, kb_id: &str, progress: Option<&UnboundedSender<IndexProgress>>) -> RagResult<IndexReport> {
        self.cancelled.lock().unwrap_or_else(PoisonError::into_inner).remove(kb_id);
        let result = self.index_inner(kb_id, progress).await;
        self.cancelled.lock().unwrap_or_else(PoisonError::into_inner).remove(kb_id);
        result
    }

    async fn index_inner(&self, kb_id: &str, progress: Option<&UnboundedSender<IndexProgress>>) -> RagResult<IndexReport> {
        let started = Instant::now();
        let kb = self.db.get_knowledge_base(kb_id).await?;
        let source: KbSource = serde_json::from_value(kb.source.clone())?;
        let dim = usize::try_from(kb.dimension).unwrap_or(0);
        let embedder = self.factory.build(&kb.embedding_model).await?;
        let pool = self.db.pool();
        let mut report = IndexReport::default();
        self.configure_media().await;
        let (mut skipped_more, mut ocr_more) = (0usize, 0usize);
        let emit = |phase: &str, total: usize, done: usize, report: &IndexReport| {
            if let Some(tx) = progress {
                let secs = started.elapsed().as_secs_f64().max(0.001);
                let _ = tx.send(IndexProgress {
                    phase: phase.to_owned(),
                    files_total: u32::try_from(total).unwrap_or(u32::MAX),
                    files_done: u32::try_from(done).unwrap_or(u32::MAX),
                    files_indexed: report.files_indexed,
                    chunks_added: report.chunks_added,
                    files_per_second: done as f64 / secs,
                });
            }
        };
        emit("scan", 0, 0, &report);

        // 1. Inventaire de la source, sans lire les fichiers.
        let work: Vec<Work> = match &source {
            KbSource::Folder { path } | KbSource::Git { path } => {
                let root = std::path::PathBuf::from(path);
                let listing = tokio::task::spawn_blocking(move || list_files(&root)).await.map_err(|e| RagError::Join(e.to_string()))??;
                for reason in listing.skipped {
                    push_capped(&mut report.files_skipped, &mut skipped_more, reason);
                }
                listing.entries.into_iter().map(Work::File).collect()
            }
            KbSource::Confluence { .. } => load_documents(&source, &self.secrets).await?.docs.into_iter().map(Work::Inline).collect(),
        };
        let total = work.len();

        // 2. Fichiers disparus, puis tri : inchangés (taille et date identiques) ou à traiter.
        let mut known = store::known_files(pool, &kb.id).await?;
        {
            let present: HashSet<&str> = work.iter().map(|w| match w { Work::File(e) => e.rel.as_str(), Work::Inline(d) => d.path.as_str() }).collect();
            let gone: Vec<String> = known.keys().filter(|p| !present.contains(p.as_str())).cloned().collect();
            for batch in gone.chunks(GROUP_FILES) {
                store::remove_files(pool, &kb.id, batch).await?;
            }
            report.files_removed = u32::try_from(gone.len()).unwrap_or(u32::MAX);
        }
        let mut todo: Vec<(Work, Option<Known>)> = Vec::new();
        for w in work {
            let before = match &w {
                Work::File(e) => known.remove(&e.rel),
                Work::Inline(d) => known.remove(&d.path),
            };
            let untouched = match (&w, &before) {
                (Work::File(e), Some(k)) => e.mtime != 0 && k.mtime == Some(e.mtime) && k.size == i64::try_from(e.size).ok(),
                _ => false,
            };
            if untouched {
                report.files_unchanged += 1;
            } else {
                todo.push((w, before));
            }
        }
        drop(known);
        let mut done = total - todo.len();
        emit("index", total, done, &report);

        // 3. Lecture et découpage en parallèle ; 4. embeddings et 5. écriture par lots.
        let readers = reader_count();
        let mut todo = todo.into_iter();
        let mut running: tokio::task::JoinSet<Outcome> = tokio::task::JoinSet::new();

        let mut group: Vec<Prepared> = Vec::new();
        let mut group_chunks = 0usize;
        let mut same: Vec<(String, Option<i64>, Option<i64>)> = Vec::new();
        let mut last_emit = Instant::now();
        let (mut t_read, mut t_flush) = (Duration::ZERO, Duration::ZERO);
        loop {
            while running.len() < readers {
                let Some((w, before)) = todo.next() else { break };
                running.spawn_blocking(move || prepare(w, before));
            }
            let waited = Instant::now();
            let Some(joined) = running.join_next().await else { break };
            t_read += waited.elapsed();
            match joined.map_err(|e| RagError::Join(e.to_string()))? {
                Outcome::Ready(p) => {
                    group_chunks += p.chunks.len();
                    group.push(p);
                }
                Outcome::Same { path, size, mtime } => {
                    report.files_unchanged += 1;
                    done += 1;
                    same.push((path, size, mtime));
                }
                Outcome::Skipped(reason) => {
                    done += 1;
                    if let Some(r) = reason {
                        push_capped(&mut report.files_skipped, &mut skipped_more, r);
                    }
                }
            }
            if group_chunks >= GROUP_CHUNKS || group.len() >= GROUP_FILES {
                done += group.len();
                let flushing = Instant::now();
                self.flush(&kb.id, &embedder, dim, &mut group, &mut report, &mut ocr_more).await?;
                t_flush += flushing.elapsed();
                group_chunks = 0;
                if self.is_cancelled(&kb.id) {
                    report.cancelled = true;
                    break;
                }
            }
            if same.len() >= GROUP_FILES {
                store::touch_files(pool, &kb.id, &same).await?;
                same.clear();
            }
            if last_emit.elapsed() >= PROGRESS_EVERY {
                emit("index", total, done, &report);
                last_emit = Instant::now();
            }
        }
        drop(running);
        if !report.cancelled {
            done += group.len();
            self.flush(&kb.id, &embedder, dim, &mut group, &mut report, &mut ocr_more).await?;
        }
        store::touch_files(pool, &kb.id, &same).await?;

        if skipped_more > 0 {
            report.files_skipped.push(format!("… et {skipped_more} autres fichiers"));
        }
        if ocr_more > 0 {
            report.files_ocr.push(format!("… et {ocr_more} autres fichiers"));
        }
        report.seconds = started.elapsed().as_secs_f64();
        tracing::info!(kb = %kb.id, total, indexed = report.files_indexed, seconds = report.seconds, read_wait = t_read.as_secs_f64(), embed_and_write = t_flush.as_secs_f64(), "indexing finished");
        emit("done", total, done, &report);
        Ok(report)
    }

    /// Calcule les embeddings du lot (plusieurs requêtes à la fois) puis l'écrit en une transaction.
    async fn flush(&self, kb_id: &str, embedder: &Arc<dyn Embedder>, dim: usize, group: &mut Vec<Prepared>, report: &mut IndexReport, ocr_more: &mut usize) -> RagResult<()> {
        if group.is_empty() {
            return Ok(());
        }
        // Le chemin en préfixe aide la recherche (« où est défini X dans foo.rs »).
        let texts: Vec<String> = group.iter().flat_map(|p| p.chunks.iter().map(move |c| format!("{}\n{}", p.path, c.content))).collect();
        let embedding = Instant::now();
        let mut vectors: Vec<Vec<f32>> = Vec::with_capacity(texts.len());
        let mut batches = texts.chunks(EMBED_BATCH).map(<[String]>::to_vec);
        loop {
            // Une vague de requêtes simultanées ; les résultats sont repris dans l'ordre des extraits.
            let wave: Vec<_> = batches
                .by_ref()
                .take(EMBED_CONCURRENCY)
                .map(|batch| {
                    let embedder = embedder.clone();
                    tokio::spawn(async move { embed_with_retry(embedder.as_ref(), &batch, dim).await })
                })
                .collect();
            if wave.is_empty() {
                break;
            }
            for request in wave {
                vectors.extend(request.await.map_err(|e| RagError::Join(e.to_string()))??);
            }
        }

        let files: Vec<FileWrite<'_>> =
            group.iter().map(|p| FileWrite { path: &p.path, hash: &p.hash, size: p.size, mtime: p.mtime, chunks: &p.chunks, existed: p.existed }).collect();
        let writing = Instant::now();
        store::write_files(self.db.pool(), kb_id, &files, &vectors).await?;
        tracing::debug!(files = files.len(), chunks = vectors.len(), embed_ms = embedding.elapsed().as_millis() as u64 - writing.elapsed().as_millis() as u64, write_ms = writing.elapsed().as_millis() as u64, "batch written");

        report.files_indexed += u32::try_from(group.len()).unwrap_or(u32::MAX);
        report.chunks_added += u32::try_from(vectors.len()).unwrap_or(u32::MAX);
        for p in group.drain(..) {
            if p.ocr {
                push_capped(&mut report.files_ocr, ocr_more, p.path);
            }
        }
        Ok(())
    }

    /// Recherche sur plusieurs bases ; chaque base est interrogée avec son propre modèle d'embedding.
    pub async fn search(&self, kb_ids: &[String], query: &str, k: usize) -> RagResult<Vec<Hit>> {
        self.search_in(kb_ids, query, k, &[]).await
    }

    /// Fichiers indexés dans les bases données (chemins distincts, triés).
    pub async fn list_files(&self, kb_ids: &[String]) -> RagResult<Vec<String>> {
        let mut all = std::collections::BTreeSet::new();
        for id in kb_ids {
            all.extend(store::list_paths(self.db.pool(), id).await?);
        }
        Ok(all.into_iter().collect())
    }

    /// Comme `search`, mais restreint aux fichiers `files` (chemins exacts ; vide = pas de restriction).
    pub async fn search_in(&self, kb_ids: &[String], query: &str, k: usize, files: &[String]) -> RagResult<Vec<Hit>> {
        let mut hits = Vec::new();
        // Un seul appel d'embedding par modèle, même si plusieurs bases le partagent.
        let mut vectors: HashMap<String, Arc<Vec<f32>>> = HashMap::new();
        for id in kb_ids {
            let kb = self.db.get_knowledge_base(id).await?;
            let vector = match vectors.get(&kb.embedding_model) {
                Some(v) => v.clone(),
                None => {
                    let embedder = self.factory.build(&kb.embedding_model).await?;
                    let Some(v) = embedder.embed(&[query.to_owned()]).await?.into_iter().next() else { continue };
                    let v = Arc::new(v);
                    vectors.insert(kb.embedding_model.clone(), v.clone());
                    v
                }
            };
            hits.extend(store::search(self.db.pool(), &kb.id, &vector, query, k, files).await?);
        }
        hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        hits.truncate(k);
        Ok(hits)
    }
}
