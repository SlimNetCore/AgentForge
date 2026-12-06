// Évite la console additionnelle sous Windows en release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod background;
mod error;
mod events;
mod relay;
mod rpc;
mod state;
mod triggers;

use anyhow::Context;
use tauri::Manager;
use tracing_subscriber::EnvFilter;


fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    tauri::Builder::default()
        // Un second lancement (double-clic alors que l'application tourne en arrière-plan) rouvre la fenêtre.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| background::show_main(app)))
        .plugin(tauri_plugin_autostart::Builder::new().args([background::ARG]).build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir().context("app data dir")?;
            std::fs::create_dir_all(&data_dir).context("create app data dir")?;
            // `setup` est synchrone : on bloque ici une seule fois pour ouvrir la base.
            let state = tauri::async_runtime::block_on(state::init(&data_dir))?;
            events::spawn_forwarder(app.handle().clone(), &state.bus);
            // Les déclencheurs lancent des tâches Tokio : ils démarrent depuis le moteur d'exécution.
            tauri::async_runtime::block_on(async { triggers::spawn(state.db.clone(), state.secrets.clone(), state.orchestrator.clone()) });
            let background_on = tauri::async_runtime::block_on(state.db.get_setting(background::SETTING)).ok().flatten().and_then(|v| v.as_bool()).unwrap_or(false);
            background::set_hide_on_close(background_on);
            app.manage(state);
            background::setup_tray(app)?;
            // Lancé à l'ouverture de session : la fenêtre reste fermée, l'application travaille en arrière-plan.
            if background::started_in_background()
                && background_on
                && let Some(window) = app.get_webview_window("main")
            {
                let _ = window.hide();
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && background::hide_on_close()
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![rpc::rpc, rpc::rpc_stream, background::background_status, background::background_set, relay::llm_relay_available, relay::llm_relay_run, relay::llm_relay_cancel])
        .run(tauri::generate_context!())
        .context("error while running AgentForge")
}
