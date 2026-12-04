use forge_core::models::{AgentMessage, DashboardStats, Task};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub async fn task_list(state: State<'_, AppState>, limit: Option<i64>) -> CommandResult<Vec<Task>> {
    Ok(state.db.list_tasks(limit.unwrap_or(100).clamp(1, 500)).await?)
}

/// Historique complet des échanges d'une tâche (inspecteur de conversation).
#[tauri::command]
pub async fn task_messages(state: State<'_, AppState>, task_id: String) -> CommandResult<Vec<AgentMessage>> {
    Ok(state.db.list_messages(&task_id).await?)
}

#[tauri::command]
pub async fn dashboard_stats(state: State<'_, AppState>) -> CommandResult<DashboardStats> {
    Ok(state.db.dashboard_stats().await?)
}

#[tauri::command]
pub async fn task_steps(state: State<'_, AppState>, task_id: String) -> CommandResult<Vec<forge_core::models::AgentStep>> {
    Ok(state.db.list_steps(&task_id).await?)
}

/// Fichier produit par un agent, pour l'aperçu dans le suivi.
#[derive(serde::Serialize)]
pub struct WorkspaceFile {
    pub mime: String,
    /// Contenu encodé en base64.
    pub data: String,
    pub size: u64,
}

/// Lit un fichier du dossier de travail des agents (confiné : pas de `..`, pas de chemin absolu).
#[tauri::command]
pub async fn workspace_file(state: State<'_, AppState>, path: String, task_id: Option<String>) -> CommandResult<WorkspaceFile> {
    use base64::Engine;
    const MAX_BYTES: usize = 60 * 1024 * 1024;
    // Dossier de l'exécution d'abord (isolation), sinon racine du dossier de travail.
    let mut root = crate::state::workspace_dir(&state.db, &state.default_workspace, task_id.as_deref()).await;
    if !root.join(path.trim()).is_file() {
        root = crate::state::workspace_dir(&state.db, &state.default_workspace, None).await;
    }
    let ws = forge_connectors::workspace::Workspace::create(&root).await?;
    let bytes = ws.read_bytes(path.trim()).await?;
    if bytes.len() > MAX_BYTES {
        return Err(crate::error::CommandError::Invalid(format!("fichier trop volumineux pour l'aperçu ({} Mo)", bytes.len() / 1_048_576)));
    }
    let ext = std::path::Path::new(path.trim()).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    };
    Ok(WorkspaceFile { mime: mime.into(), size: bytes.len() as u64, data: base64::engine::general_purpose::STANDARD.encode(&bytes) })
}

#[tauri::command]
pub async fn decisions_recent(state: State<'_, AppState>, limit: Option<i64>) -> CommandResult<Vec<forge_core::models::AgentStep>> {
    Ok(state.db.recent_decisions(limit.unwrap_or(30).clamp(1, 200)).await?)
}

/// Arrête une exécution en cours.
#[tauri::command]
pub async fn task_cancel(state: State<'_, AppState>, task_id: String) -> CommandResult<bool> {
    Ok(state.orchestrator.cancel(&task_id))
}

/// Reprend une tâche échouée ou annulée (en arrière-plan). Avec `from_agent_id`, cet agent
/// et ceux qui en dépendent sont rejoués ; sinon seuls les agents non terminés tournent.
#[tauri::command]
pub async fn task_resume(state: State<'_, AppState>, task_id: String, from_agent_id: Option<String>) -> CommandResult<()> {
    if state.orchestrator.is_running(&task_id) {
        return Err(crate::error::CommandError::Invalid("cette exécution est déjà en cours".into()));
    }
    let orch = state.orchestrator.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = orch.resume_task(&task_id, from_agent_id.as_deref()).await {
            tracing::error!(task = %task_id, error = %e, "task resume error");
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn approvals_pending(state: State<'_, AppState>) -> CommandResult<Vec<forge_orchestrator::PendingApproval>> {
    Ok(state.orchestrator.pending_approvals())
}

/// Décision humaine sur un lien « validation » : approuver (éventuellement avec un texte corrigé) ou rejeter avec des retours.
#[tauri::command]
pub async fn approval_decide(
    state: State<'_, AppState>,
    task_id: String,
    from_agent_id: String,
    approve: bool,
    edited: Option<String>,
    feedback: Option<String>,
) -> CommandResult<bool> {
    use forge_orchestrator::HumanDecision;
    let decision = if approve {
        HumanDecision::Approve { edited }
    } else {
        HumanDecision::Reject { feedback: feedback.unwrap_or_default() }
    };
    Ok(state.orchestrator.decide(&task_id, &from_agent_id, decision))
}
