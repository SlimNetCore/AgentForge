//! Sauvegardes de la base : liste, copie immédiate, restauration (appliquée au prochain démarrage) et état du système.

use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

const PENDING: &str = "restauration-en-attente.db";

#[derive(Serialize)]
pub struct BackupInfo {
    pub file: String,
    pub size: u64,
    pub modified: String,
    pub agents: i64,
    pub pipelines: i64,
}

fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("sauvegardes")
}

fn is_backup(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|e| e == "db") && p.file_name().is_some_and(|n| n != PENDING)
}

async fn list(data_dir: &Path) -> Vec<BackupInfo> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(backups_dir(data_dir)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_backup(p)).collect();
    files.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    files.reverse();
    let mut out = Vec::new();
    for f in files {
        let Ok(meta) = std::fs::metadata(&f) else { continue };
        let (agents, pipelines) = forge_db::file_content_counts(&f).await.unwrap_or((-1, -1));
        let modified = meta.modified().ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
        out.push(BackupInfo { file: f.display().to_string(), size: meta.len(), modified, agents, pipelines });
    }
    out
}

#[tauri::command]
pub async fn backup_list(state: State<'_, AppState>) -> CommandResult<Vec<BackupInfo>> {
    Ok(list(&state.data_dir).await)
}

/// Copie immédiate de la base dans `sauvegardes/` (en plus de celle du démarrage).
#[tauri::command]
pub async fn backup_now(state: State<'_, AppState>) -> CommandResult<String> {
    let dir = backups_dir(&state.data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| CommandError::Invalid(e.to_string()))?;
    let dest = dir.join(format!("manuelle-{}.db", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    state.db.snapshot_into(&dest).await?;
    Ok(dest.display().to_string())
}

/// Prépare la restauration d'une sauvegarde : elle est appliquée au prochain démarrage, avant l'ouverture de
/// la base, et la base actuelle est mise de côté (jamais supprimée).
#[tauri::command]
pub async fn backup_restore(state: State<'_, AppState>, file: String) -> CommandResult<()> {
    let src = PathBuf::from(&file);
    let dir = backups_dir(&state.data_dir);
    let inside = src.canonicalize().ok().zip(dir.canonicalize().ok()).is_some_and(|(s, d)| s.starts_with(d));
    if !inside || !is_backup(&src) {
        return Err(CommandError::Invalid("cette sauvegarde n'est pas dans le dossier des sauvegardes".into()));
    }
    forge_db::file_content_counts(&src).await.map_err(|e| CommandError::Invalid(format!("sauvegarde illisible : {e}")))?;
    std::fs::copy(&src, state.data_dir.join(PENDING)).map_err(|e| CommandError::Invalid(e.to_string()))?;
    Ok(())
}

/// Appelée au démarrage, avant d'ouvrir la base : applique une restauration demandée.
pub fn apply_pending_restore(data_dir: &Path) {
    let pending = data_dir.join(PENDING);
    if !pending.is_file() {
        return;
    }
    let aside = backups_dir(data_dir).join(format!("avant-restauration-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    if std::fs::create_dir_all(&aside).is_err() {
        tracing::warn!("restore skipped: cannot create the folder for the current database");
        return;
    }
    for ext in ["", "-wal", "-shm"] {
        let name = format!("agentforge.db{ext}");
        let from = data_dir.join(&name);
        if from.exists()
            && let Err(e) = std::fs::rename(&from, aside.join(&name))
        {
            tracing::warn!(error = %e, "restore aborted: current database could not be moved aside");
            return;
        }
    }
    match std::fs::rename(&pending, data_dir.join("agentforge.db")) {
        Ok(()) => tracing::info!(aside = %aside.display(), "database restored from a backup"),
        Err(e) => tracing::error!(error = %e, "restore failed after moving the database aside: look in the aside folder"),
    }
}

#[derive(Serialize)]
pub struct SystemStatus {
    pub disk_free_mb: Option<u64>,
    pub agents: i64,
    pub pipelines: i64,
    /// Plus récente sauvegarde qui contient des données (proposée quand la base actuelle est vide).
    pub best_backup: Option<BackupInfo>,
    pub restore_pending: bool,
}

#[cfg(windows)]
fn disk_free_mb(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free_to_caller: *mut u64, total: *mut u64, total_free: *mut u64) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let (mut free, mut total, mut total_free) = (0_u64, 0_u64, 0_u64);
    // SAFETY: `wide` est terminé par un NUL et les trois pointeurs désignent des entiers locaux valides.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) };
    (ok != 0).then_some(free / 1_048_576)
}

#[cfg(not(windows))]
fn disk_free_mb(_path: &Path) -> Option<u64> {
    None
}

/// État utile aux alertes : espace disque libre, contenu de la base, sauvegarde à proposer.
#[tauri::command]
pub async fn system_status(state: State<'_, AppState>) -> CommandResult<SystemStatus> {
    let (agents, pipelines) = state.db.content_counts().await?;
    let best_backup = if agents + pipelines == 0 { list(&state.data_dir).await.into_iter().find(|b| b.agents + b.pipelines > 0) } else { None };
    Ok(SystemStatus {
        disk_free_mb: disk_free_mb(&state.data_dir),
        agents,
        pipelines,
        best_backup,
        restore_pending: state.data_dir.join(PENDING).is_file(),
    })
}
