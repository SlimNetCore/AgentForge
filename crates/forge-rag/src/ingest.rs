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

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Les PDF sont binaires et plus volumineux (guides, livres) : limite dédiée.
const MAX_PDF_BYTES: u64 = 150 * 1024 * 1024;
const SKIP_DIRS: &[&str] = &["target", "node_modules", "dist", "build", "__pycache__", "vendor"];
const SKIP_FILES: &[&str] = &["Cargo.lock", "package-lock.json", "yarn.lock", "pnpm-lock.yaml", "poetry.lock"];

/// Documents lus + fichiers ignorés (avec la raison), pour que l'utilisateur sache pourquoi un fichier manque.
pub async fn load_documents(source: &KbSource, secrets: &SecretStore) -> RagResult<(Vec<SourceDoc>, Vec<String>)> {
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
            Ok((docs, Vec::new()))
        }
    }
}

#[cfg(test)]
fn walk(root: &Path) -> RagResult<Vec<SourceDoc>> {
    walk_with_skips(root).map(|(d, _)| d)
}

fn walk_with_skips(root: &Path) -> RagResult<(Vec<SourceDoc>, Vec<String>)> {
    if !root.is_dir() {
        return Err(RagError::Source(format!("not a directory: {}", root.display())));
    }
    let walker = ignore::WalkBuilder::new(root)
        .require_git(false)
        .filter_entry(|e| {
            !(e.file_type().is_some_and(|t| t.is_dir()) && SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref()))
        })
        .build();

    let mut docs = Vec::new();
    let mut skipped = Vec::new();
    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                tracing::warn!(error = %e, "skipping unreadable entry");
                continue;
            }
        };
        let path = entry.path();
        let is_file = entry.file_type().is_some_and(|t| t.is_file());
        let name = entry.file_name().to_string_lossy();
        if !is_file || SKIP_FILES.contains(&name.as_ref()) {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let size = entry.metadata().map_or(u64::MAX, |m| m.len());
        if size > if is_pdf { MAX_PDF_BYTES } else { MAX_FILE_BYTES } {
            skipped.push(format!("{rel} : trop volumineux ({} Mo)", size / 1_048_576));
            continue;
        }
        let content = if is_pdf {
            match extract_pdf(path) {
                Some(t) if !t.trim().is_empty() => t,
                Some(_) => {
                    skipped.push(format!("{rel} : aucun texte extractible (PDF scanné/image ?)"));
                    continue;
                }
                None => {
                    skipped.push(format!("{rel} : PDF illisible"));
                    continue;
                }
            }
        } else {
            match std::fs::read(path).ok().and_then(|b| String::from_utf8(b).ok()) {
                Some(t) if !t.contains('\0') => t,
                _ => continue, // binaire ou illisible
            }
        };
        docs.push(SourceDoc { path: rel, content });
    }
    docs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((docs, skipped))
}

/// L'extraction PDF peut paniquer sur des fichiers malformés : on l'isole.
fn extract_pdf(path: &Path) -> Option<String> {
    let result = std::panic::catch_unwind(|| pdf_extract::extract_text(path));
    match result {
        Ok(Ok(text)) => Some(text.replace('\u{c}', "\n")),
        Ok(Err(e)) => {
            tracing::warn!(file = %path.display(), error = %e, "pdf extraction failed");
            None
        }
        Err(_) => {
            tracing::warn!(file = %path.display(), "pdf extraction panicked");
            None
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
        assert_eq!(paths, vec!["README.md", "src/main.rs"]);
        Ok(())
    }

    #[test]
    fn hash_changes_with_content() {
        assert_ne!(content_hash("a"), content_hash("b"));
        assert_eq!(content_hash("a"), content_hash("a"));
    }
}
