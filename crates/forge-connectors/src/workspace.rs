//! Workspace de tâche : lecture/écriture de fichiers confinée à un dossier racine.

use std::path::{Component, Path, PathBuf};

use crate::error::{ConnectorError, ConnectorResult};

#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    pub async fn create(root: impl Into<PathBuf>) -> ConnectorResult<Self> {
        let root: PathBuf = root.into();
        tokio::fs::create_dir_all(&root).await?;
        Ok(Self { root: tokio::fs::canonicalize(&root).await? })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Résout un chemin relatif en refusant : chemins absolus, `..`, `.git`, et
    /// toute évasion via lien symbolique.
    async fn resolve(&self, rel: &str) -> ConnectorResult<PathBuf> {
        let rel_path = Path::new(rel);
        for c in rel_path.components() {
            match c {
                Component::Normal(name) if name == ".git" => {
                    return Err(ConnectorError::Path(format!("access to .git is forbidden: {rel}")));
                }
                Component::Normal(_) | Component::CurDir => {}
                _ => return Err(ConnectorError::Path(format!("path must be relative and inside the workspace: {rel}"))),
            }
        }
        let full = self.root.join(rel_path);
        // Canonicalise le plus proche ancêtre existant pour détecter les liens symboliques sortants.
        let mut probe = full.as_path();
        loop {
            if let Ok(canon) = tokio::fs::canonicalize(probe).await {
                if !canon.starts_with(&self.root) {
                    return Err(ConnectorError::Path(format!("path escapes the workspace: {rel}")));
                }
                break;
            }
            match probe.parent() {
                Some(p) => probe = p,
                None => break,
            }
        }
        Ok(full)
    }

    pub async fn read_file(&self, rel: &str) -> ConnectorResult<String> {
        Ok(tokio::fs::read_to_string(self.resolve(rel).await?).await?)
    }

    /// Chemin absolu (confiné au workspace) d'un chemin relatif, pour les outils qui produisent des fichiers binaires.
    pub async fn resolve_path(&self, rel: &str) -> ConnectorResult<PathBuf> {
        self.resolve(rel).await
    }

    /// Lit un fichier binaire du workspace (aperçu dans l'interface).
    pub async fn read_bytes(&self, rel: &str) -> ConnectorResult<Vec<u8>> {
        Ok(tokio::fs::read(self.resolve(rel).await?).await?)
    }

    /// Écrit un fichier binaire (images, PDF…), en créant les dossiers parents.
    pub async fn write_bytes(&self, rel: &str, bytes: &[u8]) -> ConnectorResult<()> {
        let path = self.resolve(rel).await?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        Ok(tokio::fs::write(path, bytes).await?)
    }

    pub async fn write_file(&self, rel: &str, content: &str) -> ConnectorResult<()> {
        let path = self.resolve(rel).await?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        Ok(tokio::fs::write(path, content).await?)
    }

    /// Ajoute à la fin d'un fichier (créé au besoin) : permet d'écrire un long fichier en plusieurs appels.
    pub async fn append_file(&self, rel: &str, content: &str) -> ConnectorResult<()> {
        use tokio::io::AsyncWriteExt;
        let path = self.resolve(rel).await?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut file = tokio::fs::OpenOptions::new().create(true).append(true).open(path).await?;
        file.write_all(content.as_bytes()).await?;
        Ok(file.flush().await?)
    }

    /// Liste un dossier (noms ; `/` final pour les sous-dossiers), `.git` exclu.
    pub async fn list_dir(&self, rel: &str) -> ConnectorResult<Vec<String>> {
        let mut rd = tokio::fs::read_dir(self.resolve(rel).await?).await?;
        let mut out = Vec::new();
        while let Some(e) = rd.next_entry().await? {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            out.push(if e.file_type().await?.is_dir() { format!("{name}/") } else { name });
        }
        out.sort();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn confines_paths() -> ConnectorResult<()> {
        let dir = std::env::temp_dir().join(format!("forge-ws-{}", std::process::id()));
        let ws = Workspace::create(&dir).await?;
        ws.write_file("src/a.txt", "hi").await?;
        assert_eq!(ws.read_file("src/a.txt").await?, "hi");
        assert_eq!(ws.list_dir("").await?, vec!["src/".to_owned()]);
        for bad in ["../x", "/etc/passwd", ".git/config", "src/../../x"] {
            assert!(ws.read_file(bad).await.is_err(), "{bad} should be rejected");
        }
        let _ = tokio::fs::remove_dir_all(&dir).await;
        Ok(())
    }
}
