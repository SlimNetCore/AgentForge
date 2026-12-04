//! Stockage des secrets (clés API LLM, tokens Jira/GitLab) dans le trousseau de l'OS.
//!
//! Les appels `keyring` sont bloquants : ils sont déportés via `spawn_blocking`
//! pour respecter la contrainte « I/O strictement asynchrone ».

use crate::error::{CoreError, CoreResult};

const SERVICE: &str = "dev.agentforge.app";

/// Clé du secret d'un fournisseur LLM.
pub fn llm_key(provider: &str) -> String {
    format!("llm:{provider}")
}

/// Clé du token d'un connecteur (jira, gitlab, github…).
pub fn connector_token(connector: &str) -> String {
    format!("connector:{connector}")
}

#[derive(Debug, Clone, Default)]
pub struct SecretStore;

impl SecretStore {
    pub fn new() -> Self {
        Self
    }

    pub async fn set(&self, key: &str, value: &str) -> CoreResult<()> {
        // Un collage depuis un gestionnaire de mots de passe ajoute souvent espaces ou retour à la ligne.
        let (key, value) = (key.to_owned(), value.trim().to_owned());
        run_blocking(move || {
            keyring::Entry::new(SERVICE, &key)
                .and_then(|e| e.set_password(&value))
                .map_err(|e| CoreError::Secret(e.to_string()))
        })
        .await
    }

    pub async fn get(&self, key: &str) -> CoreResult<String> {
        let key = key.to_owned();
        run_blocking(move || {
            let entry = keyring::Entry::new(SERVICE, &key)
                .map_err(|e| CoreError::Secret(e.to_string()))?;
            match entry.get_password() {
                Ok(v) => Ok(v.trim().to_owned()),
                Err(keyring::Error::NoEntry) => Err(CoreError::SecretNotFound(key)),
                Err(e) => Err(CoreError::Secret(e.to_string())),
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
