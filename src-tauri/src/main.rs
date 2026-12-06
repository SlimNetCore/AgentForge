// Évite la console additionnelle sous Windows en release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod background;
mod commands;
mod error;
mod events;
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
        .invoke_handler(tauri::generate_handler![
            commands::system::health,
            background::background_status,
            background::background_set,
            commands::secrets::secret_set,
            commands::secrets::secret_exists,
            commands::secrets::secret_delete,
            commands::agents::agent_list,
            commands::agents::agent_get,
            commands::agents::agent_create,
            commands::agents::agent_update,
            commands::agents::agent_delete,
            commands::pipelines::pipeline_list,
            commands::pipelines::pipeline_detail,
            commands::pipelines::pipeline_create,
            commands::pipelines::pipeline_update,
            commands::pipelines::pipeline_delete,
            commands::pipelines::pipeline_agent_add,
            commands::pipelines::pipeline_agent_remove,
            commands::pipelines::edge_add,
            commands::pipelines::edge_delete,
            commands::pipelines::pipeline_run,
            commands::pipelines::pipeline_export_preview,
            commands::pipelines::pipeline_export,
            commands::pipelines::pipeline_import,
            commands::package::package_preview,
            commands::package::package_export,
            commands::package::package_list,
            commands::backup::backup_list,
            commands::backup::backup_now,
            commands::backup::backup_restore,
            commands::backup::system_status,
            commands::tasks::task_list,
            commands::tasks::task_messages,
            commands::tasks::task_steps,
            commands::tasks::decisions_recent,
            commands::tasks::workspace_file,
            commands::cleanup::pipeline_exclusive_agents,
            commands::cleanup::pipeline_delete_full,
            commands::cleanup::workspace_usage,
            commands::cleanup::workspace_clean,
            commands::cleanup::task_delete,
            commands::lab::daily_stats,
            commands::lab::cost_insights,
            commands::lab::agent_badges,
            commands::lab::agent_options_get,
            commands::lab::agent_options_set,
            commands::lab::human_pending,
            commands::lab::human_answer,
            commands::lab::debug_arm,
            commands::lab::sandbox_status,
            commands::lab::agent_connections_get,
            commands::lab::agent_connections_set,
            commands::lab::connection_test,
            commands::lab::agent_memory_list,
            commands::lab::agent_memory_add,
            commands::lab::agent_memory_update,
            commands::lab::agent_memory_delete,
            commands::lab::agent_stats,
            commands::lab::pipeline_usage,
            commands::lab::assistant_send,
            commands::lab::agent_tool_usage,
            commands::lab::eval_judge,
            commands::lab::text_condense,
            commands::lab::mcp_test,
            commands::lab::webhook_info,
            commands::lab::webhook_token_generate,
            commands::lab::trigger_status,
            commands::lab::trigger_slack_test,
            commands::lab::trigger_email_test,
            commands::lab::agent_test,
            commands::lab::prompt_preview,
            commands::lab::tool_catalog,
            commands::lab::agent_tools_get,
            commands::lab::agent_tools_set,
            commands::lab::versions_list,
            commands::lab::pipeline_snapshot,
            commands::lab::version_restore,
            commands::lab::version_rename,
            commands::lab::audit_list,
            commands::lab::telemetry_test,
            commands::library::library_get,
            commands::library::library_sync,
            commands::library::library_install,
            commands::library::library_publish,
            commands::lab::pipeline_memory_list,
            commands::lab::pipeline_memory_add,
            commands::lab::pipeline_memory_update,
            commands::lab::pipeline_memory_delete,
            commands::lab::pipeline_memory_clear,
            commands::lab::version_runs,
            commands::lab::task_version,
            commands::lab::pipeline_current_snapshot,
            commands::tasks::task_cancel,
            commands::tasks::task_resume,
            commands::tasks::approvals_pending,
            commands::tasks::approval_decide,
            commands::tasks::dashboard_stats,
            commands::settings::settings_get,
            commands::settings::settings_set,
            commands::settings::connector_test,
            commands::settings::llm_models,
            commands::knowledge::kb_list,
            commands::knowledge::kb_list_for_agent,
            commands::knowledge::kb_create,
            commands::knowledge::kb_update,
            commands::knowledge::kb_open_source,
            commands::knowledge::kb_index,
            commands::knowledge::kb_delete,
            commands::knowledge::kb_agents_all,
            commands::knowledge::kb_index_cancel,
            commands::knowledge::kb_stats_all,
            commands::deploy::app_export,
            commands::deploy::app_export_start,
            commands::knowledge::kb_agents_set,
            commands::knowledge::chat_send,
            commands::knowledge::chat_files,
            commands::skills::skill_list,
            commands::skills::skill_list_for_agent,
            commands::skills::skill_create,
            commands::skills::skill_delete,
            commands::skills::skill_update,
            commands::skills::skill_set_status,
            commands::skills::skill_assign,
            commands::skills::skill_unassign,
        ])
        .run(tauri::generate_context!())
        .context("error while running AgentForge")
}
