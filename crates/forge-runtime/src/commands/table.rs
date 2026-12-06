//! Table unique des commandes : nom, permission requise, arguments. Générée à partir des signatures ;
//! toute nouvelle commande s'ajoute ici, sinon elle n'est appelable ni en local ni en équipe.

use serde_json::Value;

use super::caller::Permission;
use super::error::{CommandError, CommandResult};
use super::cleanup::CleanRequest;
use super::*;
use forge_core::models::{Agent, EdgeKind, KnowledgeScope, Pipeline, Skill, SkillStatus};
use forge_rag::KbSource;
use crate::Runtime;

macro_rules! call {
    (state $rt:ident, $f:path, $($a:expr),*) => { $f($rt, $($a),*) };
    (free $rt:ident, $f:path, $($a:expr),*) => { $f($($a),*) };
}

macro_rules! commands {
    ($( $perm:ident $kind:ident $module:ident :: $name:ident ( $($arg:ident : $ty:ty),* ); )*) => {
        /// Commandes de la table (hors commandes en flux, déclarées dans `dispatch`).
        #[allow(dead_code)]
        pub const NAMES: &[&str] = &[$(stringify!($name)),*];

        pub(super) fn table_permission(cmd: &str) -> Option<Permission> {
            match cmd {
                $( stringify!($name) => Some(Permission::$perm), )*
                _ => None,
            }
        }

        pub(super) async fn run(rt: &Runtime, cmd: &str, args: Value) -> CommandResult<Value> {
            match cmd {
                $( stringify!($name) => {
                    #[derive(serde::Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Args { $( $arg: $ty ),* }
                    #[allow(unused_variables)]
                    let a: Args = super::dispatch::parse(cmd, args)?;
                    super::dispatch::out(call!($kind rt, $module::$name, $(a.$arg),*).await?)
                } )*
                _ => Err(CommandError::Unknown(cmd.to_owned())),
            }
        }
    };
}

commands! {
    Read state agents::agent_list();
    Read state agents::agent_get(id: String);
    Edit state agents::agent_create(agent: Agent);
    Edit state agents::agent_update(agent: Agent);
    Edit state agents::agent_delete(id: String);
    Read state backup::backup_list();
    Admin state backup::backup_now();
    Admin state backup::backup_restore(file: String);
    Read state backup::system_status();
    Read state cleanup::pipeline_exclusive_agents(id: String);
    Edit state cleanup::pipeline_delete_full(id: String, with_agents: bool);
    Read state cleanup::workspace_usage();
    Admin state cleanup::workspace_clean(request: CleanRequest);
    Edit state cleanup::task_delete(task_id: String);
    Admin state deploy::app_export(name: String, description: String, agent_ids: Vec<String>, dest: String, port: u16, widget: Option<deploy::WidgetOptions>);
    Admin free deploy::app_export_start(dir: String);
    Read state knowledge::kb_list();
    Read state knowledge::kb_list_for_agent(agent_id: String);
    Edit state knowledge::kb_create(name: String, scope: KnowledgeScope, owner_id: Option<String>, source: KbSource, embedding_spec: String);
    Run state knowledge::kb_open_source(kb_id: String, path: String, reveal: bool);
    Edit state knowledge::kb_update(kb_id: String, name: String, source: KbSource, embedding_spec: String);
    Run state knowledge::kb_index_cancel(kb_id: String);
    Read state knowledge::kb_stats_all();
    Read state knowledge::kb_agents_all();
    Edit state knowledge::kb_agents_set(kb_id: String, agent_ids: Vec<String>);
    Edit state knowledge::kb_delete(kb_id: String);
    Read state knowledge::chat_files(agent_id: String);
    Read state activity::activity_list(limit: Option<i64>, before: Option<String>);
    Read state activity::task_started_by(task_id: String);
    Read state kb_chat::kb_conv_list(agent_id: String, owner: Option<String>);
    Read state kb_chat::kb_conv_get(id: String, owner: Option<String>);
    Run state kb_chat::kb_conv_save(agent_id: String, id: Option<String>, title: String, data: Value, owner: Option<String>);
    Run state kb_chat::kb_conv_delete(id: String, owner: Option<String>);
    Run state kb_chat::kb_conv_share(id: String, shared: bool, owner: Option<String>);
    Read state kb_chat::kb_conv_shared_list(agent_id: String, owner: Option<String>);
    Read state kb_chat::kb_conv_shared_get(id: String, owner: Option<String>);
    Run state kb_chat::kb_conv_fork(id: String, owner: Option<String>);
    Run state kb_chat::kb_conv_import_legacy(agent_id: String, owner: Option<String>);
    Run state lab::agent_test(agent: Agent, input: String, label: Option<String>);
    Read state lab::prompt_preview(agent: Agent, pipeline_id: Option<String>, input: Option<String>);
    Read state lab::tool_catalog(agent_id: Option<String>);
    Read state lab::agent_tools_get(agent_id: String);
    Edit state lab::agent_tools_set(agent_id: String, tools: Option<Vec<String>>);
    Read state lab::versions_list(entity_type: String, entity_id: String);
    Edit state lab::pipeline_snapshot(pipeline_id: String, label: String);
    Read state lab::pipeline_current_snapshot(pipeline_id: String);
    Edit state lab::version_rename(id: String, label: String);
    Read state lab::version_runs(pipeline_id: String);
    Read state lab::task_version(task_id: String);
    Admin state lab::telemetry_test();
    Read state lab::pipeline_memory_list(pipeline_id: String);
    Edit state lab::pipeline_memory_add(pipeline_id: String, content: String);
    Edit state lab::pipeline_memory_update(id: String, content: String);
    Edit state lab::pipeline_memory_delete(id: String);
    Edit state lab::pipeline_memory_clear(pipeline_id: String);
    Read state lab::audit_list(pipeline_id: Option<String>, limit: i64);
    Edit state lab::version_restore(id: String);
    Admin free lab::mcp_test(server: forge_connectors::mcp::McpServerConfig);
    Read state lab::webhook_info();
    Read state lab::trigger_status(pipeline_id: String);
    Run state lab::trigger_slack_test(channel: String);
    Admin state lab::trigger_email_test(pipeline_id: String, host: String, port: u16, user: String, folder: String, password: Option<String>);
    Admin state lab::webhook_token_generate();
    Read state lab::agent_memory_list(agent_id: String);
    Edit state lab::agent_memory_add(agent_id: String, content: String);
    Edit state lab::agent_memory_update(id: String, content: String);
    Edit state lab::agent_memory_delete(id: String);
    Read state lab::agent_tool_usage();
    Read state lab::pipeline_usage();
    Read state lab::agent_stats();
    Run state lab::eval_judge(provider: forge_core::models::LlmProvider, model: String, input: String, output: String, criteria: String);
    Run state lab::text_condense(provider: forge_core::models::LlmProvider, model: String, kind: String, text: String);
    Read state lab::agent_connections_get(agent_id: String);
    Edit state lab::agent_connections_set(agent_id: String, ids: Vec<String>);
    Admin state lab::connection_test(connection: crate::Connection);
    Read state lab::agent_options_get(agent_id: String);
    Edit state lab::agent_options_set(agent_id: String, options: forge_core::models::AgentOptions);
    Read state lab::human_pending();
    Run state lab::human_answer(id: String, answer: String);
    Run free lab::debug_arm(pipeline_id: String);
    Admin free lab::sandbox_status();
    Read state lab::cost_insights(days: Option<i64>);
    Read state lab::daily_stats(days: Option<i64>);
    Read state lab::agent_badges();
    Read state assistant::assistant_session_list(owner: Option<String>);
    Read state assistant::assistant_session_get(session_id: String, owner: Option<String>);
    Edit state assistant::assistant_session_create(provider: forge_core::models::LlmProvider, model: String, mode: Option<String>, owner: Option<String>);
    Edit state assistant::assistant_session_update(session_id: String, title: Option<String>, provider: Option<forge_core::models::LlmProvider>, model: Option<String>, mode: Option<String>, owner: Option<String>);
    Read state assistant::assistant_session_usage(session_id: String, owner: Option<String>);
    Read state assistant::assistant_turn_changes(session_id: String, turn_id: String, owner: Option<String>);
    Edit state assistant::assistant_turn_undo(session_id: String, turn_id: String, owner: Option<String>);
    Edit state assistant::assistant_session_share(session_id: String, shared: bool, owner: Option<String>);
    Read state assistant::assistant_session_shared_list(owner: Option<String>);
    Read state assistant::assistant_session_shared_get(session_id: String, owner: Option<String>);
    Edit state assistant::assistant_session_fork(session_id: String, owner: Option<String>);
    Edit state assistant::assistant_session_delete(session_id: String, owner: Option<String>);
    Edit state assistant::assistant_session_import(provider: forge_core::models::LlmProvider, model: String, title: String, turns: Vec<assistant::ImportedTurn>, owner: Option<String>);
    Edit state assistant::assistant_send(session_id: String, message: String, mentions: Option<Vec<assistant::Mention>>, owner: Option<String>);
    Read state library::library_get();
    Admin state library::library_sync(url: String);
    Admin state library::library_install(file: String);
    Admin state library::library_publish(pipeline_id: String, message: String);
    Read state package::package_preview(pipeline_ids: Vec<String>, include_env: bool);
    Admin state package::package_export(pipeline_ids: Vec<String>, include_env: bool, dest: String);
    Read free package::package_list(dir: String);
    Read state package::pipeline_export_data(pipeline_id: String);
    Edit state package::pipeline_import_data(package: Value);
    Read state pipelines::pipeline_list();
    Read state pipelines::pipeline_detail(id: String);
    Edit state pipelines::pipeline_create(name: String, description: String, trigger: Value);
    Edit state pipelines::pipeline_update(pipeline: Pipeline);
    Edit state pipelines::pipeline_delete(id: String);
    Edit state pipelines::pipeline_agent_add(pipeline_id: String, agent_id: String);
    Edit state pipelines::pipeline_agent_remove(pipeline_id: String, agent_id: String);
    Edit state pipelines::edge_add(pipeline_id: String, from_agent_id: String, to_agent_id: String, kind: EdgeKind, max_iterations: i64, condition: Option<String>);
    Edit state pipelines::edge_delete(id: String);
    Run state pipelines::pipeline_run(pipeline_id: String, title: String, input: String);
    Read state pipelines::pipeline_export_preview(pipeline_ids: Vec<String>, target: forge_skills::ExportTarget);
    Admin state pipelines::pipeline_export(pipeline_ids: Vec<String>, target: forge_skills::ExportTarget, dest: String);
    Edit state pipelines::pipeline_import(dir: String);
    Admin state secrets::secret_set(key: String, value: String);
    Read state secrets::secret_exists(key: String);
    Admin state secrets::secret_delete(key: String);
    Read state settings::settings_get(key: String);
    Edit state settings::settings_set(key: String, value: Value);
    Run state settings::connector_test(kind: String);
    Read state settings::llm_models(provider: forge_core::models::LlmProvider);
    Read state skills::skill_list();
    Read state skills::skill_list_for_agent(agent_id: String);
    Edit state skills::skill_create(skill: Skill);
    Edit state skills::skill_update(id: String, content: String);
    Edit state skills::skill_delete(id: String);
    Edit state skills::skill_set_status(id: String, status: SkillStatus);
    Edit state skills::skill_assign(agent_id: String, skill_id: String);
    Edit state skills::skill_unassign(agent_id: String, skill_id: String);
    Read state system::health();
    Read state tasks::task_list(limit: Option<i64>);
    Read state tasks::task_messages(task_id: String);
    Read state tasks::dashboard_stats();
    Read state tasks::task_steps(task_id: String);
    Read state tasks::workspace_file(path: String, task_id: Option<String>);
    Read state tasks::decisions_recent(limit: Option<i64>);
    Run state tasks::task_cancel(task_id: String);
    Run state tasks::task_resume(task_id: String, from_agent_id: Option<String>);
    Read state tasks::approvals_pending();
    Run state tasks::approval_decide(task_id: String, from_agent_id: String, approve: bool, edited: Option<String>, feedback: Option<String>);
    Edit state agents::agent_move(id: String, pos_x: f64, pos_y: f64);
    Admin state access::pipeline_access_get(pipeline_id: String);
    Admin state access::pipeline_access_set(pipeline_id: String, subjects: Vec<forge_db::access::Subject>);
    Admin state members::invitation_create(role: String, hours: Option<i64>);
    Admin state members::invitation_list();
    Admin state members::invitation_revoke(id: String);
    Admin state members::group_create(name: String);
    Admin state members::group_list();
    Admin state members::group_delete(id: String);
    Admin state members::group_set_members(id: String, user_ids: Vec<String>);
    Admin state users::user_list();
    Admin state users::user_create(email: String, name: String, role: String, password: String);
    Admin state users::user_update(id: String, name: String, role: String, disabled: bool);
    Admin state users::user_reset_password(id: String, password: String);
}
