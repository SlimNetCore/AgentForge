//! Relais de l'abonnement personnel : sur un espace d'équipe, le serveur demande à cette application d'appeler le CLI
//! `claude` du poste (abonnement du membre connecté) et d'en renvoyer la réponse.

use forge_core::llm::{ChatRequest, ChatResponse, ClaudeCodeClient, LlmClient};

/// Le CLI `claude` est-il installé sur ce poste ?
#[tauri::command]
pub async fn llm_relay_available() -> bool {
    let mut cmd = tokio::process::Command::new("claude");
    cmd.arg("--version").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // pas de fenêtre console
    match tokio::time::timeout(std::time::Duration::from_secs(5), cmd.status()).await {
        Ok(Ok(status)) => status.success(),
        _ => false,
    }
}

/// Un appel au modèle demandé par le serveur, exécuté avec l'abonnement de ce poste (outils du CLI désactivés).
#[tauri::command]
pub async fn llm_relay_run(request: ChatRequest) -> Result<ChatResponse, String> {
    ClaudeCodeClient::new().chat(request).await.map_err(|e| e.to_string())
}
