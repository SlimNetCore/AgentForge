//! Exécution en arrière-plan : icône dans la zone de notification, fermeture de la fenêtre sans quitter,
//! lancement à l'ouverture de session. Déclencheurs, planifications et webhooks continuent ainsi de tourner
//! quand la fenêtre est fermée.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Réglage (base) : `true` = lancement à l'ouverture de session et fermeture de la fenêtre dans la zone de notification.
pub const SETTING: &str = "background_mode";
/// Argument passé au lancement automatique : l'application démarre sans ouvrir sa fenêtre.
pub const ARG: &str = "--background";

static HIDE_ON_CLOSE: AtomicBool = AtomicBool::new(false);

pub fn hide_on_close() -> bool {
    HIDE_ON_CLOSE.load(Ordering::Relaxed)
}

pub fn set_hide_on_close(on: bool) {
    HIDE_ON_CLOSE.store(on, Ordering::Relaxed);
}

pub fn started_in_background() -> bool {
    std::env::args().any(|a| a == ARG)
}

pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Icône de la zone de notification : clic gauche = ouvrir, menu = Ouvrir / Quitter.
pub fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Ouvrir AgentForge", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quitter (arrête aussi les planifications)", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("AgentForge")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Le mode arrière-plan est-il actif (lancement automatique enregistré et fermeture sans quitter) ?
#[tauri::command]
pub async fn background_status(app: AppHandle) -> CommandResult<bool> {
    Ok(hide_on_close() && app.autolaunch().is_enabled().unwrap_or(false))
}

/// Active ou désactive le mode arrière-plan.
#[tauri::command]
pub async fn background_set(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> CommandResult<()> {
    let launcher = app.autolaunch();
    if enabled {
        launcher.enable().map_err(|e| CommandError::Invalid(format!("lancement automatique impossible : {e}")))?;
    } else {
        launcher.disable().map_err(|e| CommandError::Invalid(format!("désactivation impossible : {e}")))?;
    }
    set_hide_on_close(enabled);
    state.db.set_setting(SETTING, &serde_json::json!(enabled)).await?;
    Ok(())
}
