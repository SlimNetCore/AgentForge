//! Suppressions (pipeline avec ses agents, exécution) et nettoyage des fichiers laissés par les agents.
//!
//! Le nettoyage ne touche que ce que l'application a elle-même créé : les dossiers d'exécution
//! `runs/<tâche>` du dossier de travail, et ses fichiers temporaires. Les dossiers de l'utilisateur
//! (dossier de travail personnalisé, connexions des agents) ne sont jamais vidés.

use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

// ---------------------------------------------------------------- pipelines et agents

/// Agents qui n'appartiennent qu'à ce pipeline (candidats à la suppression avec lui).
async fn exclusive_agents(state: &AppState, pipeline_id: &str) -> CommandResult<Vec<forge_core::models::Agent>> {
    let mine = state.db.list_pipeline_agents(pipeline_id).await?;
    let mut elsewhere = std::collections::HashSet::new();
    for p in state.db.list_pipelines().await?.into_iter().filter(|p| p.id != pipeline_id) {
        elsewhere.extend(state.db.list_pipeline_agents(&p.id).await?);
    }
    let mut out = Vec::new();
    for id in mine.into_iter().filter(|id| !elsewhere.contains(id)) {
        if let Ok(a) = state.db.get_agent(&id).await {
            out.push(a);
        }
    }
    Ok(out)
}

/// Noms des agents utilisés uniquement par ce pipeline.
#[tauri::command]
pub async fn pipeline_exclusive_agents(state: State<'_, AppState>, id: String) -> CommandResult<Vec<String>> {
    Ok(exclusive_agents(&state, &id).await?.into_iter().map(|a| a.name).collect())
}

/// Supprime un pipeline ; avec `with_agents`, supprime aussi les agents qu'il était seul à utiliser.
/// Renvoie les noms des agents supprimés.
#[tauri::command]
pub async fn pipeline_delete_full(state: State<'_, AppState>, id: String, with_agents: bool) -> CommandResult<Vec<String>> {
    if state.db.list_tasks(500).await?.iter().any(|t| t.pipeline_id.as_deref() == Some(&id) && state.orchestrator.is_running(&t.id)) {
        return Err(CommandError::Invalid("une exécution de ce pipeline est en cours : arrêtez-la d'abord".into()));
    }
    let agents = if with_agents { exclusive_agents(&state, &id).await? } else { Vec::new() };
    state.db.delete_pipeline(&id).await?;
    let mut removed = Vec::new();
    for a in agents {
        state.db.delete_agent(&a.id).await?;
        removed.push(a.name);
    }
    Ok(removed)
}

// ---------------------------------------------------------------- fichiers des agents

fn dir_stats(dir: &Path) -> (u64, u64) {
    let (mut bytes, mut files) = (0_u64, 0_u64);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                bytes += meta.len();
                files += 1;
            }
        }
    }
    (bytes, files)
}

/// Dossier `runs` du dossier de travail (là où chaque exécution écrit ses fichiers).
async fn runs_dir(state: &AppState) -> PathBuf {
    crate::state::workspace_dir(&state.db, &state.default_workspace, None).await.join("runs")
}

/// Fichiers temporaires créés par l'application (images intermédiaires de la compilation PDF).
fn temp_files() -> Vec<PathBuf> {
    std::fs::read_dir(std::env::temp_dir())
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("forge-pdf-")))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Serialize)]
pub struct RunFiles {
    pub task_id: String,
    /// Titre de l'exécution ; absent si elle a été supprimée (dossier orphelin).
    pub title: Option<String>,
    pub status: Option<String>,
    pub bytes: u64,
    pub files: u64,
    /// Dernière modification du dossier (RFC 3339).
    pub modified: Option<String>,
    pub running: bool,
}

#[derive(Serialize)]
pub struct WorkspaceUsage {
    pub runs_dir: String,
    pub runs: Vec<RunFiles>,
    pub total_bytes: u64,
    pub temp_bytes: u64,
    pub temp_files: u64,
}

/// Inventaire des fichiers laissés par les agents, par exécution.
#[tauri::command]
pub async fn workspace_usage(state: State<'_, AppState>) -> CommandResult<WorkspaceUsage> {
    let dir = runs_dir(&state).await;
    let tasks = state.db.list_tasks(2000).await?;
    let scan = dir.clone();
    let folders: Vec<(String, u64, u64, Option<String>)> = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&scan) else { return out };
        for e in rd.flatten().filter(|e| e.path().is_dir()) {
            let (bytes, files) = dir_stats(&e.path());
            let modified = e.metadata().ok().and_then(|m| m.modified().ok()).map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339());
            out.push((e.file_name().to_string_lossy().into_owned(), bytes, files, modified));
        }
        out
    })
    .await
    .map_err(|e| CommandError::Invalid(e.to_string()))?;

    let mut runs: Vec<RunFiles> = folders
        .into_iter()
        .map(|(task_id, bytes, files, modified)| {
            let task = tasks.iter().find(|t| t.id == task_id);
            RunFiles {
                running: state.orchestrator.is_running(&task_id),
                title: task.map(|t| t.title.clone()),
                status: task.map(|t| t.status.as_str().to_owned()),
                task_id,
                bytes,
                files,
                modified,
            }
        })
        .collect();
    runs.sort_by(|a, b| b.modified.cmp(&a.modified));
    let temps = temp_files();
    Ok(WorkspaceUsage {
        runs_dir: dir.display().to_string(),
        total_bytes: runs.iter().map(|r| r.bytes).sum(),
        temp_bytes: temps.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum(),
        temp_files: temps.len() as u64,
        runs,
    })
}

/// Supprime le dossier d'une exécution. Le nom doit être un simple identifiant (pas de chemin), et le
/// dossier résolu doit rester dans `runs` : rien d'autre ne peut être effacé par cette voie.
async fn remove_run_dir(state: &AppState, task_id: &str) -> CommandResult<u64> {
    if task_id.is_empty() || !task_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(CommandError::Invalid(format!("identifiant d'exécution invalide : {task_id}")));
    }
    if state.orchestrator.is_running(task_id) {
        return Err(CommandError::Invalid("cette exécution est en cours".into()));
    }
    let runs = runs_dir(state).await;
    let target = runs.join(task_id);
    if !target.is_dir() {
        return Ok(0);
    }
    let (runs_real, target_real) = (std::fs::canonicalize(&runs).map_err(|e| CommandError::Invalid(e.to_string()))?, std::fs::canonicalize(&target).map_err(|e| CommandError::Invalid(e.to_string()))?);
    if target_real.parent() != Some(runs_real.as_path()) {
        return Err(CommandError::Invalid("dossier hors du dossier des exécutions".into()));
    }
    let (bytes, _) = dir_stats(&target_real);
    tokio::fs::remove_dir_all(&target_real).await.map_err(|e| CommandError::Invalid(format!("suppression impossible : {e}")))?;
    Ok(bytes)
}

#[derive(serde::Deserialize)]
pub struct CleanRequest {
    /// Exécutions dont les fichiers sont à supprimer.
    #[serde(default)]
    pub task_ids: Vec<String>,
    /// Supprime aussi les fichiers temporaires de l'application.
    #[serde(default)]
    pub temp: bool,
}

/// Supprime les fichiers des exécutions choisies (et les temporaires). Renvoie le nombre d'octets libérés.
#[tauri::command]
pub async fn workspace_clean(state: State<'_, AppState>, request: CleanRequest) -> CommandResult<u64> {
    let mut freed = 0_u64;
    for id in &request.task_ids {
        // Une exécution en cours est ignorée plutôt que de faire échouer tout le nettoyage.
        if state.orchestrator.is_running(id) {
            continue;
        }
        freed += remove_run_dir(&state, id).await?;
    }
    if request.temp {
        for p in temp_files() {
            if let Ok(meta) = std::fs::metadata(&p)
                && std::fs::remove_file(&p).is_ok() {
                    freed += meta.len();
                }
        }
    }
    Ok(freed)
}

/// Supprime une exécution : sa trace (étapes, échanges) et ses fichiers.
#[tauri::command]
pub async fn task_delete(state: State<'_, AppState>, task_id: String) -> CommandResult<()> {
    if state.orchestrator.is_running(&task_id) {
        return Err(CommandError::Invalid("cette exécution est en cours : arrêtez-la d'abord".into()));
    }
    remove_run_dir(&state, &task_id).await?;
    Ok(state.db.delete_task(&task_id).await?)
}
