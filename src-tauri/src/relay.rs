//! Relais de l'abonnement personnel : sur un espace d'équipe, le serveur demande à cette application d'appeler le CLI
//! `claude` du poste (abonnement du membre connecté) et d'en renvoyer la réponse.

use forge_core::llm::{ChatRequest, ChatResponse, ClaudeCodeClient, LlmClient, Usage};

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

/// Appels simultanés au plus : un serveur ne peut pas lancer une rafale de processus `claude` sur ce poste.
static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

type Running = std::collections::HashMap<String, tokio::task::AbortHandle>;

fn running() -> &'static std::sync::Mutex<Running> {
    static RUNNING: std::sync::OnceLock<std::sync::Mutex<Running>> = std::sync::OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

#[derive(serde::Serialize)]
pub struct RelayReply {
    response: ChatResponse,
    usage: Usage,
}

/// Un appel au modèle demandé par le serveur, exécuté avec l'abonnement de ce poste (outils du CLI désactivés).
/// `id` permet de l'annuler (`llm_relay_cancel`) ; les jetons consommés repartent avec la réponse.
#[tauri::command]
pub async fn llm_relay_run(id: String, request: ChatRequest) -> Result<RelayReply, String> {
    let _permit = LIMIT.acquire().await.map_err(|e| e.to_string())?;
    let task = tokio::spawn(async move {
        let client = ClaudeCodeClient::new();
        let result = client.chat(request).await;
        (result, client.take_usage())
    });
    if let Ok(mut map) = running().lock() {
        map.insert(id.clone(), task.abort_handle());
    }
    let outcome = task.await;
    if let Ok(mut map) = running().lock() {
        map.remove(&id);
    }
    match outcome {
        Ok((Ok(response), usage)) => Ok(RelayReply { response, usage }),
        Ok((Err(e), _)) => Err(e.to_string()),
        Err(_) => Err("appel annulé".into()),
    }
}

/// Le serveur n'attend plus la réponse : le processus `claude` correspondant est arrêté.
#[tauri::command]
pub fn llm_relay_cancel(id: String) {
    if let Ok(mut map) = running().lock()
        && let Some(handle) = map.remove(&id)
    {
        handle.abort();
    }
}
