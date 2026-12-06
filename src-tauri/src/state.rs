//! État partagé injecté dans les commandes Tauri : c'est le moteur commun avec le mode serveur (`forge-runtime`).

use std::path::Path;


pub type AppState = forge_runtime::Runtime;

/// Applique une restauration de sauvegarde en attente, puis ouvre la base et prépare le moteur.
pub async fn init(data_dir: &Path) -> anyhow::Result<AppState> {
    forge_runtime::commands::backup::apply_pending_restore(data_dir);
    AppState::init(data_dir).await
}
