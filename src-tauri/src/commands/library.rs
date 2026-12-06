//! Bibliothèque partagée : un dépôt Git de paquets `.agentforge.json` qu'une équipe met en commun.
//! Le dépôt est cloné dans les données de l'application ; on y installe des pipelines et on y publie les siens.

use std::path::{Path, PathBuf};

use forge_connectors::git::LocalGit;
use forge_core::secrets::connector_token;
use serde::Serialize;
use serde_json::json;
use tauri::State;

use crate::commands::package::{self, PackageInfo};
use crate::commands::pipelines::ImportReport;
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Réglage : `{ url, synced_at }`.
const SETTING: &str = "library";
/// Jeton propre à la bibliothèque (dépôt privé) ; à défaut, celui du connecteur GitHub ou GitLab.
pub const TOKEN_KEY: &str = "library_token";
/// Profondeur de recherche des paquets dans le dépôt.
const MAX_DEPTH: usize = 4;

#[derive(Serialize)]
pub struct LibraryItem {
    /// Chemin du paquet sur cette machine (à passer à `library_install`).
    pub file: String,
    /// Chemin dans le dépôt.
    pub path: String,
    pub pipelines: Vec<String>,
    pub description: String,
    pub agents: usize,
    pub skills: usize,
    pub exported_at: String,
    /// Un pipeline de même nom existe déjà ici.
    pub installed: bool,
}

#[derive(Serialize)]
pub struct LibraryState {
    pub url: String,
    pub synced_at: Option<String>,
    pub items: Vec<LibraryItem>,
}

fn invalid(e: impl std::fmt::Display) -> CommandError {
    CommandError::Invalid(e.to_string())
}

/// Dossier du clone : un par adresse de dépôt.
fn clone_dir(data_dir: &Path, url: &str) -> PathBuf {
    let mut name = String::new();
    for c in url.trim().trim_end_matches(".git").chars() {
        name.push(if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' });
    }
    data_dir.join("bibliotheque").join(name.trim_matches('-'))
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < MAX_DEPTH && e.file_name() != ".git" {
                walk(&p, depth + 1, out);
            }
        } else if p.to_string_lossy().ends_with(package::EXTENSION) {
            out.push(p);
        }
    }
}

async fn saved(state: &AppState) -> CommandResult<(String, Option<String>)> {
    let v = state.db.get_setting(SETTING).await?.unwrap_or_default();
    let text = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_owned);
    Ok((text("url").unwrap_or_default(), text("synced_at")))
}

async fn token(state: &AppState, url: &str) -> Option<String> {
    if let Ok(t) = state.secrets.get(TOKEN_KEY).await {
        return Some(t);
    }
    let connector = if url.contains("github.com") { "github" } else { "gitlab" };
    state.secrets.get(&connector_token(connector)).await.ok()
}

async fn items(state: &AppState, root: &Path) -> CommandResult<Vec<LibraryItem>> {
    let mut files = Vec::new();
    walk(root, 0, &mut files);
    files.sort();
    let known: Vec<String> = state.db.list_pipelines().await?.into_iter().map(|p| p.name.to_lowercase()).collect();
    Ok(package::describe(&files)
        .await
        .into_iter()
        .map(|PackageInfo { file, pipelines, description, agents, skills, exported_at }| LibraryItem {
            path: Path::new(&file).strip_prefix(root).map_or_else(|_| file.clone(), |p| p.to_string_lossy().replace('\\', "/")),
            installed: pipelines.iter().any(|n| known.contains(&n.to_lowercase())),
            file,
            pipelines,
            description,
            agents,
            skills,
            exported_at,
        })
        .collect())
}

async fn current(state: &AppState) -> CommandResult<LibraryState> {
    let (url, synced_at) = saved(state).await?;
    let root = clone_dir(&state.data_dir, &url);
    let items = if url.is_empty() || !root.is_dir() { Vec::new() } else { items(state, &root).await? };
    Ok(LibraryState { url, synced_at, items })
}

/// Clone le dépôt s'il ne l'est pas encore, sinon le remet au niveau du serveur.
async fn refresh(state: &AppState, url: &str) -> CommandResult<LocalGit> {
    let root = clone_dir(&state.data_dir, url);
    let token = token(state, url).await;
    if root.join(".git").is_dir() {
        let repo = LocalGit::at(&root);
        repo.update(token.as_deref()).await.map_err(|e| invalid(format!("mise à jour de la bibliothèque impossible : {e}")))?;
        return Ok(repo);
    }
    if let Some(parent) = root.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(invalid)?;
    }
    // Un clone interrompu laisse un dossier inutilisable : on repart de zéro.
    let _ = tokio::fs::remove_dir_all(&root).await;
    LocalGit::clone_repo(url, &root, token.as_deref())
        .await
        .map_err(|e| invalid(format!("clonage impossible ({url}) : {e}. Pour un dépôt privé, renseignez un jeton d'accès.")))
}

/// État connu de la bibliothèque, sans accès réseau.
#[tauri::command]
pub async fn library_get(state: State<'_, AppState>) -> CommandResult<LibraryState> {
    current(&state).await
}

/// Enregistre l'adresse du dépôt et le synchronise.
#[tauri::command]
pub async fn library_sync(state: State<'_, AppState>, url: String) -> CommandResult<LibraryState> {
    let url = url.trim().to_owned();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(invalid("l'adresse du dépôt doit commencer par https:// (ex. https://github.com/equipe/pipelines.git)"));
    }
    refresh(&state, &url).await?;
    state.db.set_setting(SETTING, &json!({ "url": url, "synced_at": chrono::Utc::now().to_rfc3339() })).await?;
    current(&state).await
}

/// Installe un paquet de la bibliothèque : rien n'est écrasé, les homonymes reçoivent « (import) ».
#[tauri::command]
pub async fn library_install(state: State<'_, AppState>, file: String) -> CommandResult<ImportReport> {
    let (url, _) = saved(&state).await?;
    let root = clone_dir(&state.data_dir, &url).canonicalize().map_err(|_| invalid("la bibliothèque n'est pas synchronisée"))?;
    let path = PathBuf::from(&file).canonicalize().map_err(|_| invalid(format!("paquet introuvable : {file}")))?;
    if !path.starts_with(&root) {
        return Err(invalid("ce fichier ne fait pas partie de la bibliothèque"));
    }
    let mut report = ImportReport { formats: vec![], agents_created: vec![], agents_reused: vec![], skills_created: vec![], skills_reused: vec![], pipelines_created: vec![], warnings: vec![] };
    package::import_package(&state, &path, &mut report).await?;
    Ok(report)
}

/// Publie un pipeline dans la bibliothèque (commit + push). Mémoires, connexions et réglages de la machine n'y vont pas.
#[tauri::command]
pub async fn library_publish(state: State<'_, AppState>, pipeline_id: String, message: String) -> CommandResult<String> {
    let (url, _) = saved(&state).await?;
    if url.is_empty() {
        return Err(invalid("renseignez d'abord l'adresse de la bibliothèque"));
    }
    let repo = refresh(&state, &url).await?;
    let (name, json) = package::shareable(&state, &pipeline_id).await?;
    let file = format!("{name}{}", package::EXTENSION);
    tokio::fs::write(repo.path().join(&file), json).await.map_err(invalid)?;
    let message = if message.trim().is_empty() { format!("Publie {name}") } else { message.trim().to_owned() };
    repo.commit_all(&message, "AgentForge", "agentforge@localhost").await.map_err(|e| {
        if e.to_string().contains("nothing to commit") { invalid("ce pipeline est déjà publié à l'identique") } else { invalid(e) }
    })?;
    let branch = repo.current_branch().await?;
    let token = token(&state, &url).await;
    repo.push(&branch, token.as_deref())
        .await
        .map_err(|e| invalid(format!("envoi refusé par le dépôt : {e}. Vérifiez que le jeton a le droit d'écrire.")))?;
    state.db.set_setting(SETTING, &json!({ "url": url, "synced_at": chrono::Utc::now().to_rfc3339() })).await?;
    Ok(file)
}
