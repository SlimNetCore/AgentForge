//! Diffusion temps réel des interactions inter-agents : relaie le `MessageBus`
//! vers les Tauri Events consommés par le store Zustand.

use forge_orchestrator::MessageBus;
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast::error::RecvError;

/// Nom unique de l'événement ; le payload est un `BusEvent` (type TS généré).
pub const FORGE_EVENT: &str = "forge:event";

pub fn spawn_forwarder(app: AppHandle, bus: &MessageBus) {
    let mut rx = bus.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if let Err(e) = app.emit(FORGE_EVENT, &event) {
                        tracing::warn!(error = %e, "failed to emit bus event");
                    }
                }
                // Consommateur trop lent : on saute les événements perdus et on continue.
                Err(RecvError::Lagged(n)) => tracing::warn!(skipped = n, "event forwarder lagged"),
                Err(RecvError::Closed) => break,
            }
        }
    });
}
