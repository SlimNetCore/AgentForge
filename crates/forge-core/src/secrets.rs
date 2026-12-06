//! Stockage des secrets (clés API LLM, tokens Jira/GitLab) dans le trousseau de l'OS.
//!
//! Les appels `keyring` sont bloquants : ils sont déportés via `spawn_blocking`
//! pour respecter la contrainte « I/O strictement asynchrone ».

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use aes_gcm::aead::{Aead, Generate, KeyInit, Nonce};
use aes_gcm::Aes256Gcm;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};

const NONCE_LEN: usize = 12;

const SERVICE: &str = "dev.agentforge.app";

/// Clé du secret d'un fournisseur LLM.
pub fn llm_key(provider: &str) -> String {
    format!("llm:{provider}")
}

/// Clé du token d'un connecteur (jira, gitlab, github…).
pub fn connector_token(connector: &str) -> String {
    format!("connector:{connector}")
}

/// Nom de la variable d'environnement de secours d'un secret : `ANTHROPIC_API_KEY` / `OPENAI_API_KEY`
/// pour les fournisseurs LLM, sinon `AGENTFORGE_SECRET_<CLÉ>` (ex. `AGENTFORGE_SECRET_CONNECTOR_JIRA`).
/// Sert aux applications exportées, qui tournent sans le trousseau du poste de création.
pub fn env_name(key: &str) -> String {
    match key.strip_prefix("llm:") {
        Some(provider) if !provider.is_empty() => format!("{}_API_KEY", provider.to_ascii_uppercase()),
        _ => format!("AGENTFORGE_SECRET_{}", key.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect::<String>()),
    }
}

fn from_env(key: &str) -> Option<String> {
    std::env::var(env_name(key)).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Secrets chiffrés dans un fichier : pour un serveur d'équipe, qui n'a pas de trousseau et dont les
/// administrateurs saisissent les clés depuis l'interface.
struct FileStore {
    path: PathBuf,
    cipher: Aes256Gcm,
    /// Une seule écriture à la fois : le fichier est relu puis réécrit en entier.
    lock: Mutex<()>,
}

impl std::fmt::Debug for FileStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileStore").field("path", &self.path).finish_non_exhaustive()
    }
}

impl FileStore {
    fn read(&self) -> CoreResult<BTreeMap<String, String>> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| CoreError::Secret(format!("fichier des secrets illisible : {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(CoreError::Secret(format!("fichier des secrets illisible : {e}"))),
        }
    }

    fn write(&self, all: &BTreeMap<String, String>) -> CoreResult<()> {
        let text = serde_json::to_string_pretty(all).map_err(|e| CoreError::Secret(e.to_string()))?;
        // Écriture puis renommage : une coupure ne laisse jamais un fichier à moitié écrit.
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &self.path)).map_err(|e| CoreError::Secret(format!("écriture des secrets impossible : {e}")))
    }

    fn seal(&self, value: &str) -> CoreResult<String> {
        let nonce = Nonce::<Aes256Gcm>::try_generate().map_err(|e| CoreError::Secret(format!("aléa indisponible : {e}")))?;
        let sealed = self.cipher.encrypt(&nonce, value.as_bytes()).map_err(|_| CoreError::Secret("chiffrement impossible".into()))?;
        Ok(B64.encode([nonce.as_slice(), sealed.as_slice()].concat()))
    }

    fn open(&self, sealed: &str) -> CoreResult<String> {
        let wrong_key = || CoreError::Secret("secret indéchiffrable : la clé maîtresse (AGENTFORGE_MASTER_KEY) n'est pas celle qui l'a chiffré".into());
        let bytes = B64.decode(sealed).map_err(|_| wrong_key())?;
        if bytes.len() < NONCE_LEN {
            return Err(wrong_key());
        }
        let (nonce, data) = bytes.split_at(NONCE_LEN);
        let nonce = Nonce::<Aes256Gcm>::try_from(nonce).map_err(|_| wrong_key())?;
        let plain = self.cipher.decrypt(&nonce, data).map_err(|_| wrong_key())?;
        String::from_utf8(plain).map_err(|_| wrong_key())
    }

    fn get(&self, key: &str) -> CoreResult<Option<String>> {
        self.read()?.get(key).map(|v| self.open(v)).transpose()
    }

    fn set(&self, key: &str, value: Option<&str>) -> CoreResult<()> {
        let _guard = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut all = self.read()?;
        match value {
            Some(v) => {
                all.insert(key.to_owned(), self.seal(v)?);
            }
            None => {
                all.remove(key);
            }
        }
        self.write(&all)
    }
}

/// Le trousseau du poste par défaut ; un fichier chiffré pour un serveur d'équipe (`encrypted`).
#[derive(Debug, Clone, Default)]
pub struct SecretStore {
    file: Option<Arc<FileStore>>,
}

impl SecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Secrets conservés dans `path`, chiffrés (AES-256-GCM) avec une clé dérivée de `master_key`.
    /// Échoue si le fichier existe et a été chiffré avec une autre clé maîtresse.
    pub fn encrypted(path: PathBuf, master_key: &str) -> CoreResult<Self> {
        let key = Sha256::digest(master_key.trim().as_bytes());
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| CoreError::Secret(e.to_string()))?;
        let store = FileStore { path, cipher, lock: Mutex::new(()) };
        for sealed in store.read()?.values() {
            store.open(sealed)?;
        }
        Ok(Self { file: Some(Arc::new(store)) })
    }

    /// `true` si les secrets vivent dans un fichier chiffré (serveur d'équipe) et non dans le trousseau.
    pub fn is_encrypted_file(&self) -> bool {
        self.file.is_some()
    }

    pub async fn set(&self, key: &str, value: &str) -> CoreResult<()> {
        // Un collage depuis un gestionnaire de mots de passe ajoute souvent espaces ou retour à la ligne.
        let (key, value) = (key.to_owned(), value.trim().to_owned());
        if let Some(file) = self.file.clone() {
            return run_blocking(move || file.set(&key, Some(&value))).await;
        }
        run_blocking(move || {
            keyring::Entry::new(SERVICE, &key)
                .and_then(|e| e.set_password(&value))
                .map_err(|e| CoreError::Secret(e.to_string()))
        })
        .await
    }

    pub async fn get(&self, key: &str) -> CoreResult<String> {
        let key = key.to_owned();
        if let Some(file) = self.file.clone() {
            // Fichier d'abord, puis variable d'environnement (clés fournies au démarrage du serveur).
            return run_blocking(move || file.get(&key)?.or_else(|| from_env(&key)).ok_or(CoreError::SecretNotFound(key))).await;
        }
        run_blocking(move || {
            let entry = keyring::Entry::new(SERVICE, &key)
                .map_err(|e| CoreError::Secret(e.to_string()))?;
            match entry.get_password() {
                Ok(v) => Ok(v.trim().to_owned()),
                // Sans entrée dans le trousseau (ou sans trousseau, sur un serveur) : variable d'environnement.
                Err(keyring::Error::NoEntry) => from_env(&key).ok_or(CoreError::SecretNotFound(key)),
                Err(e) => from_env(&key).ok_or_else(|| CoreError::Secret(e.to_string())),
            }
        })
        .await
    }

    pub async fn exists(&self, key: &str) -> CoreResult<bool> {
        match self.get(key).await {
            Ok(_) => Ok(true),
            Err(CoreError::SecretNotFound(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Idempotent : supprimer un secret absent n'est pas une erreur.
    pub async fn delete(&self, key: &str) -> CoreResult<()> {
        let key = key.to_owned();
        if let Some(file) = self.file.clone() {
            return run_blocking(move || file.set(&key, None)).await;
        }
        run_blocking(move || {
            let entry = keyring::Entry::new(SERVICE, &key)
                .map_err(|e| CoreError::Secret(e.to_string()))?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(CoreError::Secret(e.to_string())),
            }
        })
        .await
    }
}

async fn run_blocking<T, F>(f: F) -> CoreResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> CoreResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| CoreError::Join(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_encrypted_store_keeps_secrets_out_of_the_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("secrets.enc");
        let store = SecretStore::encrypted(path.clone(), "clé maîtresse")?;
        assert!(!store.exists("llm:essai-chiffre").await?);
        store.set("llm:essai-chiffre", " sk-très-secret \n").await?;
        assert_eq!(store.get("llm:essai-chiffre").await?, "sk-très-secret");
        assert!(!std::fs::read_to_string(&path)?.contains("sk-très-secret"));
        // Relu par un autre processus avec la même clé ; refusé avec une autre.
        assert_eq!(SecretStore::encrypted(path.clone(), "clé maîtresse")?.get("llm:essai-chiffre").await?, "sk-très-secret");
        let wrong = SecretStore::encrypted(path.clone(), "autre clé");
        assert!(matches!(&wrong, Err(CoreError::Secret(m)) if m.contains("AGENTFORGE_MASTER_KEY")), "{wrong:?}");
        store.delete("llm:essai-chiffre").await?;
        store.delete("llm:essai-chiffre").await?;
        assert!(!store.exists("llm:essai-chiffre").await?);
        Ok(())
    }

    #[test]
    fn env_names_follow_provider_conventions() {
        assert_eq!(env_name("llm:anthropic"), "ANTHROPIC_API_KEY");
        assert_eq!(env_name("llm:openai"), "OPENAI_API_KEY");
        assert_eq!(env_name("connector:conn:ab-1"), "AGENTFORGE_SECRET_CONNECTOR_CONN_AB_1");
    }
}
