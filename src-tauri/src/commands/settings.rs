//! Paramètres non secrets (instances Jira/GitLab, fournisseurs LLM, quotas) et tests de connexion.
//! Les tokens/clés passent par `secret_set` (trousseau) et ne sont jamais stockés ici.

use forge_connectors::gitlab::GitLabClient;
use forge_connectors::jira::JiraClient;
use forge_core::secrets::{connector_token, SecretStore};
use serde_json::Value;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>, key: String) -> CommandResult<Option<Value>> {
    Ok(state.db.get_setting(&key).await?)
}

#[tauri::command]
pub async fn settings_set(state: State<'_, AppState>, key: String, value: Value) -> CommandResult<()> {
    Ok(state.db.set_setting(&key, &value).await?)
}

fn field(cfg: &Value, name: &str) -> CommandResult<String> {
    cfg.get(name)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| CommandError::Invalid(format!("missing setting '{name}'")))
}

async fn token(secrets: &SecretStore, connector: &str) -> CommandResult<String> {
    Ok(secrets.get(&connector_token(connector)).await?)
}

/// Teste une connexion avec la configuration et le token enregistrés ;
/// renvoie un message lisible (utilisateur Jira, nom du projet GitLab).
#[tauri::command]
pub async fn connector_test(state: State<'_, AppState>, kind: String) -> CommandResult<String> {
    let cfg = state
        .db
        .get_setting(&kind)
        .await?
        .ok_or_else(|| CommandError::Invalid(format!("'{kind}' is not configured yet")))?;
    match kind.as_str() {
        "jira" => {
            let client = JiraClient::new(&field(&cfg, "base_url")?, &field(&cfg, "email")?, &token(&state.secrets, "jira").await?);
            Ok(format!("Connecté en tant que {}", client.ping().await.map_err(CommandError::from)?))
        }
        "gitlab" => {
            let client =
                GitLabClient::new(&field(&cfg, "base_url")?, &token(&state.secrets, "gitlab").await?, &field(&cfg, "project")?);
            Ok(format!("Projet accessible : {}", client.ping().await.map_err(CommandError::from)?))
        }
        other => Err(CommandError::Invalid(format!("unknown connector '{other}'"))),
    }
}

/// Teste l'accès à un fournisseur LLM (clé valide, serveur joignable) et renvoie ses modèles.
#[tauri::command]
pub async fn llm_models(state: State<'_, AppState>, provider: forge_core::models::LlmProvider) -> CommandResult<Vec<String>> {
    let client = forge_core::llm::client_for(provider, &state.secrets).await?;
    Ok(client.list_models().await?)
}
