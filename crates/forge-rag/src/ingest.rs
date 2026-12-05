//! Sources de documents : dossier, dépôt Git local (fichiers texte/code/Markdown/PDF) et Confluence.

use std::path::{Path, PathBuf};

use forge_connectors::confluence::ConfluenceClient;
use forge_core::secrets::{connector_token, SecretStore};
use serde::{Deserialize, Serialize};

use crate::error::{RagError, RagResult};

/// Définition d'une source, stockée en JSON dans `knowledge_bases.source`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KbSource {
    Folder { path: String },
    /// Dépôt Git local : mêmes règles qu'un dossier (`.gitignore` respecté, `.git` ignoré).
    Git { path: String },
    /// Le token est lu dans le trousseau (`connector:confluence`).
    Confluence { base_url: String, email: String, space_key: String },
}

#[derive(Debug, Clone)]
pub struct SourceDoc {
    /// Chemin relatif (séparateur `/`) ou `confluence:<ESPACE>/<titre>`.
    pub path: String,
    pub content: String,
}

/// Documents lus, avec ce qui a été ignoré et ce qui a dû passer par l'OCR.
pub struct Loaded {
    pub docs: Vec<SourceDoc>,
    /// Fichiers non indexés, avec la raison.
    pub skipped: Vec<String>,
    /// PDF lus par reconnaissance optique.
    pub ocr: Vec<String>,
}

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Les PDF et documents Office sont binaires et plus volumineux (images incluses) : limite dédiée.
const MAX_PDF_BYTES: u64 = 150 * 1024 * 1024;
const SKIP_DIRS: &[&str] = &["target", "node_modules", "dist", "build", "__pycache__", "vendor"];
const SKIP_FILES: &[&str] = &["Cargo.lock", "package-lock.json", "yarn.lock", "pnpm-lock.yaml", "poetry.lock"];

/// Fichier trouvé dans la source, pas encore lu.
#[derive(Debug, Clone)]
pub struct FileEntry {
    /// Chemin relatif à la racine, séparateur `/`.
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
    /// Date de modification, en nanosecondes depuis 1970 (0 si inconnue).
    pub mtime: i64,
    pub is_pdf: bool,
}

/// Fichiers d'un dossier, sans leur contenu, et ceux écartés d'emblée (trop volumineux).
pub struct Listing {
    pub entries: Vec<FileEntry>,
    pub skipped: Vec<String>,
}

/// Résultat de la lecture d'un fichier.
pub enum Read {
    Text { content: String, ocr: bool },
    /// Binaire ou illisible : écarté sans message. Avec une raison : signalé à l'utilisateur.
    Skip(Option<String>),
}

/// Pages d'une source distante (Confluence), chargées en mémoire.
pub async fn load_documents(source: &KbSource, secrets: &SecretStore) -> RagResult<Loaded> {
    match source {
        KbSource::Folder { path } | KbSource::Git { path } => {
            let root = PathBuf::from(path);
            tokio::task::spawn_blocking(move || walk_with_skips(&root)).await.map_err(|e| RagError::Join(e.to_string()))?
        }
        KbSource::Confluence { base_url, email, space_key } => {
            let token = secrets.get(&connector_token("confluence")).await?;
            let pages = ConfluenceClient::new(base_url, email, &token).list_pages(space_key).await?;
            let docs = pages
                .into_iter()
                .map(|p| SourceDoc {
                    path: format!("confluence:{space_key}/{}", p.title),
                    content: format!("{}\n\nSource : {}\n\n{}", p.title, p.url, p.text),
                })
                .collect();
            Ok(Loaded { docs, skipped: Vec::new(), ocr: Vec::new() })
        }
    }
}

#[cfg(test)]
fn walk(root: &Path) -> RagResult<Vec<SourceDoc>> {
    walk_with_skips(root).map(|l| l.docs)
}

/// Parcourt le dossier sur plusieurs fils et renvoie ses fichiers sans les lire : sur un très grand
/// corpus, c'est ce qui permet de reconnaître les fichiers inchangés (taille + date) sans les ouvrir.
pub fn list_files(root: &Path) -> RagResult<Listing> {
    use std::sync::mpsc;

    if !root.is_dir() {
        return Err(RagError::Source(format!("not a directory: {}", root.display())));
    }
    let walker = ignore::WalkBuilder::new(root)
        .require_git(false)
        .filter_entry(|e| !(e.file_type().is_some_and(|t| t.is_dir()) && SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref())))
        .build_parallel();

    let (tx, rx) = mpsc::channel::<Result<FileEntry, String>>();
    walker.run(|| {
        let tx = tx.clone();
        Box::new(move |entry| {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    tracing::warn!(error = %e, "skipping unreadable entry");
                    return ignore::WalkState::Continue;
                }
            };
            let name = entry.file_name().to_string_lossy();
            if !entry.file_type().is_some_and(|t| t.is_file()) || SKIP_FILES.contains(&name.as_ref()) {
                return ignore::WalkState::Continue;
            }
            let path = entry.path();
            let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
            let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
            let meta = entry.metadata().ok();
            let size = meta.as_ref().map_or(u64::MAX, std::fs::Metadata::len);
            let kind = crate::media::kind(path);
            // Les fichiers « autres » trop gros ne sont écartés qu'après lecture de leur début : un binaire reçoit une fiche, un texte énorme est refusé.
            let limit = if is_pdf || crate::office::is_office(path) { MAX_PDF_BYTES } else { crate::media::max_bytes(kind) };
            let item = if size > limit && (kind != crate::media::Kind::Other || size > MAX_PDF_BYTES * 20) {
                Err(format!("{rel} : trop volumineux ({} Mo)", size / 1_048_576))
            } else {
                let mtime = meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .and_then(|d| i64::try_from(d.as_nanos()).ok())
                    .unwrap_or(0);
                Ok(FileEntry { rel, abs: path.to_path_buf(), size, mtime, is_pdf })
            };
            let _ = tx.send(item);
            ignore::WalkState::Continue
        })
    });
    drop(tx);

    let mut listing = Listing { entries: Vec::new(), skipped: Vec::new() };
    for item in rx {
        match item {
            Ok(e) => listing.entries.push(e),
            Err(reason) => listing.skipped.push(reason),
        }
    }
    // Ordre stable : les rapports et la reprise après interruption ne dépendent pas du parcours parallèle.
    listing.entries.sort_by(|a, b| a.rel.cmp(&b.rel));
    listing.skipped.sort();
    Ok(listing)
}

/// Limite les extractions de PDF simultanées au nombre de cœurs : contrairement à la lecture d'un
/// fichier texte, c'est du calcul et de la mémoire (jusqu'à 150 Mo par document, plus l'OCR).
struct PdfSlot;

static PDF_SLOTS: (std::sync::Mutex<usize>, std::sync::Condvar) = (std::sync::Mutex::new(0), std::sync::Condvar::new());

impl PdfSlot {
    fn take() -> Self {
        let max = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
        let (count, freed) = &PDF_SLOTS;
        let mut busy = count.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while *busy >= max {
            busy = freed.wait(busy).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *busy += 1;
        Self
    }
}

impl Drop for PdfSlot {
    fn drop(&mut self) {
        let (count, freed) = &PDF_SLOTS;
        *count.lock().unwrap_or_else(std::sync::PoisonError::into_inner) -= 1;
        freed.notify_one();
    }
}

/// Archives imbriquées lues au plus sur ce nombre de niveaux.
const MAX_NESTED_ARCHIVES: u8 = 2;
/// Texte maximal repris d'une archive (le reste est signalé).
const MAX_ARCHIVE_TEXT: usize = 20 * 1024 * 1024;

/// Lit un fichier : texte tel quel, PDF par sa couche de texte ou par OCR, Office, archive, image, audio/vidéo,
/// et pour tout autre binaire une fiche (nom, type, taille) qui le rend au moins cherchable par son nom.
pub fn read_file(entry: &FileEntry) -> Read {
    read_at(entry, 0)
}

fn read_archive(entry: &FileEntry, depth: u8) -> Read {
    if depth >= MAX_NESTED_ARCHIVES {
        return Read::Skip(Some(format!("{} : archive imbriquée trop profondément", entry.rel)));
    }
    let Ok(dir) = tempfile::tempdir() else { return Read::Skip(Some(format!("{} : dossier temporaire indisponible", entry.rel))) };
    let count = match crate::media::extract_archive(&entry.abs, dir.path()) {
        Ok(n) => n,
        Err(reason) => return Read::Skip(Some(format!("{} : {reason}", entry.rel))),
    };
    let listing = match list_files(dir.path()) {
        Ok(l) => l,
        Err(e) => return Read::Skip(Some(format!("{} : {e}", entry.rel))),
    };
    let (mut text, mut ocr, mut read) = (format!("Archive : {} ({count} fichiers)

", entry.rel), false, 0_usize);
    for inner in &listing.entries {
        if text.len() > MAX_ARCHIVE_TEXT {
            text.push_str("
[… le reste de l'archive n'est pas repris]
");
            break;
        }
        if let Read::Text { content, ocr: by_ocr } = read_at(inner, depth + 1) {
            text.push_str(&format!("=== {} ===
{content}

", inner.rel));
            ocr |= by_ocr;
            read += 1;
        }
    }
    if read == 0 {
        return Read::Skip(Some(format!("{} : archive sans contenu lisible", entry.rel)));
    }
    Read::Text { content: text, ocr }
}

fn read_at(entry: &FileEntry, depth: u8) -> Read {
    use crate::media::Kind;
    let kind = crate::media::kind(&entry.abs);
    match kind {
        Kind::Archive => return read_archive(entry, depth),
        Kind::Audio | Kind::Video => {
            let what = if kind == Kind::Audio { "Enregistrement audio" } else { "Vidéo" };
            return match crate::media::transcribe(&entry.abs, entry.size) {
                Ok(text) => Read::Text { content: format!("{}Transcription :
{text}", crate::media::stub(&entry.rel, entry.size, what)), ocr: false },
                Err(reason) => Read::Skip(Some(format!("{} : {reason}", entry.rel))),
            };
        }
        Kind::Image => {
            let head = crate::media::stub(&entry.rel, entry.size, "Image");
            return match crate::ocr::ocr_image(&entry.abs) {
                Ok(text) if !text.trim().is_empty() => Read::Text { content: format!("{head}Texte reconnu dans l'image :
{text}"), ocr: true },
                _ => Read::Text { content: head, ocr: false },
            };
        }
        Kind::Other => {}
    }
    if entry.is_pdf {
        let _slot = PdfSlot::take();
        return match extract_pdf(&entry.abs) {
            Ok(pdf) => Read::Text { content: pdf.text, ocr: pdf.ocr },
            Err(reason) => Read::Skip(Some(format!("{} : {reason}", entry.rel))),
        };
    }
    if crate::office::is_office(&entry.abs) {
        return match crate::office::extract_office(&entry.abs) {
            Ok(content) => Read::Text { content, ocr: false },
            Err(reason) => Read::Skip(Some(format!("{} : {reason}", entry.rel))),
        };
    }
    if entry.size > MAX_FILE_BYTES {
        return if crate::media::looks_binary(&entry.abs) {
            Read::Text { content: crate::media::stub(&entry.rel, entry.size, "Fichier binaire"), ocr: false }
        } else {
            Read::Skip(Some(format!("{} : trop volumineux ({} Mo)", entry.rel, entry.size / 1_048_576)))
        };
    }
    match std::fs::read(&entry.abs).ok().and_then(|b| String::from_utf8(b).ok()) {
        Some(t) if !t.contains('\0') => Read::Text { content: t, ocr: false },
        _ if std::fs::metadata(&entry.abs).is_ok() => Read::Text { content: crate::media::stub(&entry.rel, entry.size, "Fichier binaire"), ocr: false },
        _ => Read::Skip(None), // illisible
    }
}

fn walk_with_skips(root: &Path) -> RagResult<Loaded> {
    let listing = list_files(root)?;
    let (mut docs, mut skipped, mut ocr) = (Vec::new(), listing.skipped, Vec::new());
    for entry in &listing.entries {
        match read_file(entry) {
            Read::Text { content, ocr: by_ocr } => {
                if by_ocr {
                    ocr.push(entry.rel.clone());
                }
                docs.push(SourceDoc { path: entry.rel.clone(), content });
            }
            Read::Skip(Some(reason)) => skipped.push(reason),
            Read::Skip(None) => {}
        }
    }
    Ok(Loaded { docs, skipped, ocr })
}

/// Texte d'un PDF et façon dont il a été obtenu.
struct PdfText {
    text: String,
    /// Vrai si le texte vient de la reconnaissance optique (PDF d'images ou couche de texte illisible).
    ocr: bool,
}

/// Résultats d'OCR gardés pendant la session : relire 50 pages d'images à chaque réindexation serait trop lent.
fn ocr_cached(path: &Path) -> Result<String, String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Key = (PathBuf, u64, Option<std::time::SystemTime>);
    static CACHE: OnceLock<Mutex<HashMap<Key, String>>> = OnceLock::new();
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let key: Key = (path.to_path_buf(), meta.len(), meta.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
        return Ok(hit.clone());
    }
    let text = crate::ocr::ocr_pdf(path)?;
    cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, text.clone());
    Ok(text)
}

/// Extrait le texte d'un PDF : couche de texte d'abord (deux lecteurs, le second tolère des fichiers
/// que le premier refuse), puis OCR si elle est absente ou illisible. `Err` porte la raison affichée à l'utilisateur.
fn extract_pdf(path: &Path) -> Result<PdfText, String> {
    // Les deux lecteurs peuvent paniquer sur des fichiers malformés : chacun est isolé.
    let direct = std::panic::catch_unwind(|| pdf_extract::extract_text(path)).ok().and_then(Result::ok).or_else(|| {
        std::panic::catch_unwind(|| {
            let doc = lopdf::Document::load(path).ok()?;
            let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
            doc.extract_text(&pages).ok()
        })
        .ok()
        .flatten()
    });
    let layer = direct.map(|t| t.replace('\u{c}', "\n")).filter(|t| !t.trim().is_empty());
    if let Some(text) = layer.as_ref().filter(|t| !crate::ocr::looks_garbled(t)) {
        return Ok(PdfText { text: text.clone(), ocr: false });
    }
    let why = if layer.is_some() { "couche de texte illisible" } else { "aucune couche de texte (PDF d'images)" };
    match ocr_cached(path) {
        Ok(text) if !text.trim().is_empty() => Ok(PdfText { text, ocr: true }),
        Ok(_) => Err(format!("{why}, et la reconnaissance de texte n'a rien lu")),
        Err(e) => {
            tracing::warn!(file = %path.display(), error = %e, "pdf OCR failed");
            Err(format!("{why} ; {e}"))
        }
    }
}

/// Empreinte FNV-1a 64 bits (détection de changement, pas de sécurité).
pub fn content_hash(s: &str) -> String {
    let h = s.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_filters_binary_ignored_and_build_dirs() -> RagResult<()> {
        let dir = tempfile::tempdir().map_err(|e| RagError::Source(e.to_string()))?;
        let w = |rel: &str, bytes: &[u8]| -> RagResult<()> {
            let p = dir.path().join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| RagError::Source(e.to_string()))?;
            }
            std::fs::write(p, bytes).map_err(|e| RagError::Source(e.to_string()))
        };
        w("src/main.rs", b"fn main() {}")?;
        w("README.md", b"# Titre")?;
        w("target/debug/x.rs", b"fn ignored() {}")?;
        w("logo.png", &[0x89, 0x50, 0, 1, 2])?;
        w(".gitignore", b"secret.txt\n")?;
        w("secret.txt", b"token")?;
        let docs = walk(dir.path())?;
        let paths: Vec<_> = docs.iter().map(|d| d.path.as_str()).collect();
        // Le binaire n'est pas ignoré : il reçoit une fiche (nom, type, taille) qui le rend cherchable.
        assert_eq!(paths, vec!["README.md", "logo.png", "src/main.rs"]);
        Ok(())
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn archives_are_read_as_folders_and_binaries_get_a_card() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("procedures.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("guide/deploiement.md", opts).unwrap();
        z.write_all("Lancer kubectl apply sur le cluster".as_bytes()).unwrap();
        z.start_file("image.bin", opts).unwrap();
        z.write_all(&[0, 1, 2, 3]).unwrap();
        z.finish().unwrap();
        let docs = walk(dir.path()).unwrap();
        let doc = docs.iter().find(|d| d.path == "procedures.zip").unwrap();
        assert!(doc.content.contains("=== guide/deploiement.md ===") && doc.content.contains("kubectl apply"));
        assert!(doc.content.contains("Fichier binaire : image.bin"));
    }

    #[test]
    fn hash_changes_with_content() {
        assert_ne!(content_hash("a"), content_hash("b"));
        assert_eq!(content_hash("a"), content_hash("a"));
    }
}
