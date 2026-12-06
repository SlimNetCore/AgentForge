//! Banc d'essai d'un agent, permissions d'outils par agent et historique des versions.

use forge_core::models::{Agent, Task, Version};
use serde::Serialize;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

// ---------------------------------------------------------------- banc d'essai

/// Lance un agent seul sur une consigne (en arrière-plan). `agent` peut être un brouillon non
/// enregistré : c'est la configuration reçue qui est exécutée, ce qui permet de comparer des variantes.
#[tauri::command]
pub async fn agent_test(state: State<'_, AppState>, agent: Agent, input: String, label: Option<String>) -> CommandResult<Task> {
    if input.trim().is_empty() {
        return Err(CommandError::Invalid("la consigne d'essai est vide".into()));
    }
    let title = format!("Essai · {}{}", agent.name, label.map(|l| format!(" ({l})")).unwrap_or_default());
    let task = state.orchestrator.create_agent_task(&agent, &title, &input).await?;
    let (orch, to_run) = (state.orchestrator.clone(), task.clone());
    tauri::async_runtime::spawn(async move {
        if let Err(e) = orch.execute_agent_task(&to_run, agent).await {
            tracing::error!(task = %to_run.id, error = %e, "agent test error");
        }
    });
    Ok(task)
}

/// Prompt système tel qu'il serait envoyé pour cet agent (brouillon compris), découpé par origine.
/// `input` est une consigne d'exemple pour résoudre les variables qui dépendent de la tâche.
#[tauri::command]
pub async fn prompt_preview(state: State<'_, AppState>, agent: Agent, pipeline_id: Option<String>, input: Option<String>) -> CommandResult<forge_orchestrator::prompt::PromptPreview> {
    let input = input.filter(|i| !i.trim().is_empty());
    Ok(forge_orchestrator::prompt::preview(&state.db, &agent, pipeline_id.as_deref(), input.as_deref(), true).await)
}

// ---------------------------------------------------------------- outils

#[derive(Serialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
}

/// Outils actuellement disponibles pour les agents (selon les connecteurs configurés).
#[tauri::command]
pub async fn tool_catalog(state: State<'_, AppState>, agent_id: Option<String>) -> CommandResult<Vec<ToolInfo>> {
    Ok(state.tools.build(None, agent_id.as_deref()).await.specs().into_iter().map(|s| ToolInfo { name: s.name, description: s.description }).collect())
}

/// `null` = l'agent a accès à tous les outils.
#[tauri::command]
pub async fn agent_tools_get(state: State<'_, AppState>, agent_id: String) -> CommandResult<Option<Vec<String>>> {
    Ok(state.db.agent_tools(&agent_id).await?)
}

#[tauri::command]
pub async fn agent_tools_set(state: State<'_, AppState>, agent_id: String, tools: Option<Vec<String>>) -> CommandResult<()> {
    Ok(state.db.set_agent_tools(&agent_id, tools.as_deref()).await?)
}

// ---------------------------------------------------------------- versions

/// Enregistre l'état actuel d'un agent avant sa modification.
pub async fn snapshot_agent(state: &AppState, agent_id: &str, label: &str) -> CommandResult<()> {
    let current = state.db.get_agent(agent_id).await?;
    // Position et date de modification neutralisées : déplacer un nœud ne crée pas de version.
    let current = Agent { pos_x: 0.0, pos_y: 0.0, updated_at: current.created_at, ..current };
    let json = serde_json::to_string(&current).map_err(|e| CommandError::Invalid(e.to_string()))?;
    Ok(state.db.add_version("agent", agent_id, label, &json).await?)
}

/// Enregistre l'état actuel d'un skill avant sa modification.
pub async fn snapshot_skill(state: &AppState, skill_id: &str, label: &str) -> CommandResult<()> {
    let current = state.db.get_skill(skill_id).await?;
    Ok(state.db.add_version("skill", skill_id, label, &current.content).await?)
}

#[tauri::command]
pub async fn versions_list(state: State<'_, AppState>, entity_type: String, entity_id: String) -> CommandResult<Vec<Version>> {
    Ok(state.db.list_versions(&entity_type, &entity_id).await?)
}

/// Enregistre l'état actuel du pipeline (structure, réglages, configuration des agents) comme version nommée.
#[tauri::command]
pub async fn pipeline_snapshot(state: State<'_, AppState>, pipeline_id: String, label: String) -> CommandResult<()> {
    state.db.save_pipeline_version(&pipeline_id, label.trim()).await?;
    Ok(())
}

/// État actuel du pipeline, au format d'une version (pour le comparer aux versions enregistrées).
#[tauri::command]
pub async fn pipeline_current_snapshot(state: State<'_, AppState>, pipeline_id: String) -> CommandResult<String> {
    serde_json::to_string(&state.db.pipeline_snapshot(&pipeline_id).await?).map_err(|e| CommandError::Invalid(e.to_string()))
}

#[tauri::command]
pub async fn version_rename(state: State<'_, AppState>, id: String, label: String) -> CommandResult<()> {
    Ok(state.db.set_version_label(&id, &label).await?)
}

/// Exécutions et résultats de chaque version d'un pipeline.
#[tauri::command]
pub async fn version_runs(state: State<'_, AppState>, pipeline_id: String) -> CommandResult<Vec<forge_db::snapshots::VersionRuns>> {
    Ok(state.db.version_runs(&pipeline_id).await?)
}

/// Version du pipeline utilisée par une exécution.
#[tauri::command]
pub async fn task_version(state: State<'_, AppState>, task_id: String) -> CommandResult<Option<forge_db::snapshots::TaskVersion>> {
    Ok(state.db.task_version(&task_id).await?)
}

/// Envoie un span d'essai au collecteur OpenTelemetry configuré ; renvoie ce qu'il a répondu.
#[tauri::command]
pub async fn telemetry_test(state: State<'_, AppState>) -> CommandResult<String> {
    forge_runtime::telemetry::test(&state.db, &state.secrets).await.map_err(CommandError::Invalid)
}

/// Mémoire partagée d'un pipeline : notes communes à ses agents.
#[tauri::command]
pub async fn pipeline_memory_list(state: State<'_, AppState>, pipeline_id: String) -> CommandResult<Vec<forge_db::shared_memory::PipelineMemory>> {
    Ok(state.db.list_pipeline_memories(&pipeline_id).await?)
}

#[tauri::command]
pub async fn pipeline_memory_add(state: State<'_, AppState>, pipeline_id: String, content: String) -> CommandResult<forge_db::shared_memory::PipelineMemory> {
    if content.trim().is_empty() {
        return Err(CommandError::Invalid("la note est vide".into()));
    }
    Ok(state.db.add_pipeline_memory(&pipeline_id, &content, "Vous", None).await?)
}

#[tauri::command]
pub async fn pipeline_memory_update(state: State<'_, AppState>, id: String, content: String) -> CommandResult<()> {
    if content.trim().is_empty() {
        return Err(CommandError::Invalid("la note est vide".into()));
    }
    Ok(state.db.update_pipeline_memory(&id, &content).await?)
}

#[tauri::command]
pub async fn pipeline_memory_delete(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.db.delete_pipeline_memory(&id).await?)
}

#[tauri::command]
pub async fn pipeline_memory_clear(state: State<'_, AppState>, pipeline_id: String) -> CommandResult<u64> {
    Ok(state.db.clear_pipeline_memories(&pipeline_id).await?)
}

/// Journal d'audit : actions des agents (appels d'outils), les plus récentes d'abord.
#[tauri::command]
pub async fn audit_list(state: State<'_, AppState>, pipeline_id: Option<String>, limit: i64) -> CommandResult<Vec<forge_db::audit::AuditEntry>> {
    Ok(state.db.list_audit(pipeline_id.as_deref(), limit).await?)
}

/// Restaure une version. L'état actuel est d'abord enregistré, donc la restauration est réversible.
/// Renvoie les agents de la version qui n'existent plus (pipelines seulement).
#[tauri::command]
pub async fn version_restore(state: State<'_, AppState>, id: String) -> CommandResult<Vec<String>> {
    let v = state.db.get_version(&id).await?;
    let bad = |e: serde_json::Error| CommandError::Invalid(format!("version illisible : {e}"));
    match v.entity_type.as_str() {
        "agent" => {
            snapshot_agent(&state, &v.entity_id, "avant restauration").await?;
            let old: Agent = serde_json::from_str(&v.content).map_err(bad)?;
            let current = state.db.get_agent(&v.entity_id).await?;
            // La position sur le canevas n'est pas un réglage : on garde l'actuelle.
            state
                .db
                .update_agent(&Agent { id: current.id, pos_x: current.pos_x, pos_y: current.pos_y, updated_at: chrono::Utc::now(), ..old })
                .await?;
        }
        "skill" => {
            snapshot_skill(&state, &v.entity_id, "avant restauration").await?;
            let manifest = forge_skills::SkillManifest::parse(&v.content)?;
            state.db.update_skill(&v.entity_id, &manifest.name, &manifest.description, &v.content).await?;
        }
        "pipeline" => {
            state.db.save_pipeline_version(&v.entity_id, "avant restauration").await?;
            let old: forge_db::snapshots::PipelineSnapshot = serde_json::from_str(&v.content).map_err(bad)?;
            return Ok(state.db.restore_pipeline_snapshot(&v.entity_id, &old).await?);
        }
        other => return Err(CommandError::Invalid(format!("type de version inconnu : {other}"))),
    }
    Ok(Vec::new())
}

// ---------------------------------------------------------------- MCP et webhook

/// Lance le serveur MCP décrit et renvoie les outils qu'il expose (test de configuration).
#[tauri::command]
pub async fn mcp_test(server: forge_connectors::mcp::McpServerConfig) -> CommandResult<Vec<String>> {
    let client = forge_connectors::mcp::McpClient::connect(&server).await.map_err(CommandError::Invalid)?;
    let tools = client.list_tools().await.map_err(CommandError::Invalid)?;
    Ok(tools.into_iter().map(|t| forge_connectors::mcp::exposed_name(&server.name, &t.name)).collect())
}

#[derive(Serialize)]
pub struct WebhookInfo {
    pub port: u16,
    pub has_token: bool,
}

#[tauri::command]
pub async fn webhook_info(state: State<'_, AppState>) -> CommandResult<WebhookInfo> {
    Ok(WebhookInfo {
        port: crate::triggers::webhook_port(&state.db).await,
        has_token: state.secrets.exists(crate::triggers::WEBHOOK_SECRET).await.unwrap_or(false),
    })
}

/// Dernière erreur du déclencheur d'un pipeline (`null` quand tout va bien).
#[tauri::command]
pub async fn trigger_status(state: State<'_, AppState>, pipeline_id: String) -> CommandResult<Option<serde_json::Value>> {
    Ok(state.db.get_setting(&forge_runtime::triggers::status_key(&pipeline_id)).await?.filter(|v| !v.is_null()))
}

/// Vérifie l'accès au canal Slack avec le jeton de bot enregistré.
#[tauri::command]
pub async fn trigger_slack_test(state: State<'_, AppState>, channel: String) -> CommandResult<String> {
    forge_runtime::slack::test(&state.secrets, &channel).await.map_err(|e| CommandError::Invalid(e.to_string()))
}

/// Vérifie l'accès à la boîte aux lettres ; sans mot de passe fourni, celui du trousseau est utilisé.
#[tauri::command]
pub async fn trigger_email_test(state: State<'_, AppState>, pipeline_id: String, host: String, port: u16, user: String, folder: String, password: Option<String>) -> CommandResult<String> {
    let password = match password.filter(|p| !p.is_empty()) {
        Some(p) => p,
        None => state.secrets.get(&forge_runtime::email::secret_key(&pipeline_id)).await.map_err(|_| CommandError::Invalid("Saisissez le mot de passe de la boîte.".into()))?,
    };
    let t = forge_runtime::email::EmailTrigger { host: &host, port, user: &user, folder: &folder, from_contains: "", subject_contains: "" };
    forge_runtime::email::test(&t, &password).await.map_err(|e| CommandError::Invalid(e.to_string()))
}

/// Crée (ou remplace) le jeton du webhook. Il n'est montré qu'à ce moment : il est ensuite gardé dans le trousseau.
#[tauri::command]
pub async fn webhook_token_generate(state: State<'_, AppState>) -> CommandResult<String> {
    let token = format!("{}{}", forge_db::new_id(), forge_db::new_id()).replace('-', "");
    state.secrets.set(crate::triggers::WEBHOOK_SECRET, &token).await?;
    Ok(token)
}

// ---------------------------------------------------------------- mémoire, statistiques, évaluation

#[tauri::command]
pub async fn agent_memory_list(state: State<'_, AppState>, agent_id: String) -> CommandResult<Vec<forge_core::models::AgentMemory>> {
    Ok(state.db.list_memories(&agent_id).await?)
}

#[tauri::command]
pub async fn agent_memory_add(state: State<'_, AppState>, agent_id: String, content: String) -> CommandResult<forge_core::models::AgentMemory> {
    if content.trim().is_empty() {
        return Err(CommandError::Invalid("la note est vide".into()));
    }
    Ok(state.db.add_memory(&agent_id, &content).await?)
}

#[tauri::command]
pub async fn agent_memory_update(state: State<'_, AppState>, id: String, content: String) -> CommandResult<()> {
    Ok(state.db.update_memory(&id, &content).await?)
}

#[tauri::command]
pub async fn agent_memory_delete(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.db.delete_memory(&id).await?)
}

/// Par agent : nombre d'appels de chaque outil dans l'historique. Sert à proposer une liste d'outils
/// fondée sur l'usage réel plutôt que sur une supposition.
#[tauri::command]
pub async fn agent_tool_usage(state: State<'_, AppState>) -> CommandResult<std::collections::HashMap<String, std::collections::HashMap<String, i64>>> {
    let mut out: std::collections::HashMap<String, std::collections::HashMap<String, i64>> = std::collections::HashMap::new();
    for (agent, tool, calls) in state.db.agent_tool_usage().await? {
        out.entry(agent).or_default().insert(tool, calls);
    }
    Ok(out)
}

#[tauri::command]
pub async fn pipeline_usage(state: State<'_, AppState>) -> CommandResult<Vec<forge_db::versions::PipelineUsage>> {
    Ok(state.db.pipeline_usage().await?)
}

#[tauri::command]
pub async fn agent_stats(state: State<'_, AppState>) -> CommandResult<Vec<forge_core::models::AgentStat>> {
    Ok(state.db.agent_stats().await?)
}

#[derive(Serialize)]
pub struct Judgement {
    /// Note de 0 à 10.
    pub score: f64,
    pub reason: String,
}

/// Fait noter une sortie par un modèle « juge » selon des critères rédigés par l'utilisateur.
#[tauri::command]
pub async fn eval_judge(
    state: State<'_, AppState>,
    provider: forge_core::models::LlmProvider,
    model: String,
    input: String,
    output: String,
    criteria: String,
) -> CommandResult<Judgement> {
    use forge_core::llm::{ChatMessage, ChatRequest};
    let client = forge_core::llm::client_for(provider, &state.secrets).await?;
    let system = "Tu es un évaluateur rigoureux et impartial. On te donne une consigne, la réponse produite et des critères. \
                  Note la réponse de 0 à 10 selon les critères uniquement (10 = tous les critères pleinement remplis). \
                  Réponds UNIQUEMENT par un objet JSON : {\"score\": <nombre>, \"reason\": \"<justification en une ou deux phrases>\"}.";
    let user = format!("# Consigne\n{input}\n\n# Critères\n{criteria}\n\n# Réponse à évaluer\n{output}");
    let resp = client
        .chat(ChatRequest { model, temperature: 0.0, messages: vec![ChatMessage::system(system), ChatMessage::user(user)], tools: vec![] })
        .await?;
    let text = resp.content;
    let json = text.find('{').zip(text.rfind('}')).map(|(a, b)| &text[a..=b]).unwrap_or(&text);
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|_| CommandError::Invalid(format!("réponse du juge illisible : {}", text.chars().take(200).collect::<String>())))?;
    let score = v["score"].as_f64().ok_or_else(|| CommandError::Invalid("le juge n'a pas donné de note".into()))?.clamp(0.0, 10.0);
    Ok(Judgement { score, reason: v["reason"].as_str().unwrap_or_default().to_owned() })
}

/// Propose une version plus courte d'un skill (`kind` = « skill ») ou des instructions d'un agent, sans
/// en retirer de règle. Rien n'est enregistré : le texte est rendu à l'interface, qui le fait valider.
#[tauri::command]
pub async fn text_condense(state: State<'_, AppState>, provider: forge_core::models::LlmProvider, model: String, kind: String, text: String) -> CommandResult<String> {
    use forge_core::llm::{ChatMessage, ChatRequest};
    if text.trim().is_empty() {
        return Err(CommandError::Invalid("le texte à raccourcir est vide".into()));
    }
    let what = if kind == "skill" { "le contenu d'un skill (une procédure donnée à un agent IA)" } else { "les instructions système d'un agent IA" };
    let system = format!(
        "On te donne {what}. Ce texte est renvoyé au modèle à chaque appel : réécris-le en plus court, sans changer ce que l'agent doit faire.\n\
         À GARDER, sans exception : chaque règle, contrainte, étape, critère de fin et format de sortie ; les noms d'outils, commandes, chemins, \
         identifiants et valeurs chiffrées, à l'identique ; les blocs de code qui servent de modèle.\n\
         À RETIRER : répétitions, introductions et conclusions, justifications longues, exemples qui disent deux fois la même chose \
         (un exemple par cas suffit), formules de politesse, consignes déjà évidentes pour un modèle.\n\
         FORME : même langue que l'original, Markdown, mêmes titres de sections, listes plutôt que paragraphes. Vise la moitié de la longueur ; \
         si le texte est déjà dense, raccourcis moins plutôt que de perdre une règle.\n\
         Réponds UNIQUEMENT par le texte réécrit : pas de commentaire, pas de frontmatter, pas de bloc de code qui l'entoure."
    );
    let client = forge_core::llm::client_for(provider, &state.secrets).await?;
    let resp = client.chat(ChatRequest { model, temperature: 0.0, messages: vec![ChatMessage::system(system), ChatMessage::user(text)], tools: vec![] }).await?;
    let out = resp.content.trim();
    // Certains modèles entourent malgré tout leur réponse d'un bloc de code.
    let out = out.strip_prefix("```markdown").or_else(|| out.strip_prefix("```md")).and_then(|s| s.strip_suffix("```")).map(str::trim).unwrap_or(out);
    if out.is_empty() {
        return Err(CommandError::Invalid("le modèle n'a rien proposé".into()));
    }
    Ok(out.to_owned())
}

// ---------------------------------------------------------------- connexions par agent

/// Identifiants des connexions attribuées à l'agent (vide = connecteurs globaux).
#[tauri::command]
pub async fn agent_connections_get(state: State<'_, AppState>, agent_id: String) -> CommandResult<Vec<String>> {
    Ok(state.db.agent_connection_ids(&agent_id).await?)
}

#[tauri::command]
pub async fn agent_connections_set(state: State<'_, AppState>, agent_id: String, ids: Vec<String>) -> CommandResult<()> {
    Ok(state.db.set_agent_connections(&agent_id, &ids).await?)
}

/// Vérifie qu'une connexion fonctionne (dossier ou fichier présent, jeton accepté par le service).
#[tauri::command]
pub async fn connection_test(state: State<'_, AppState>, connection: crate::state::Connection) -> CommandResult<String> {
    use forge_connectors::github::GitHubClient;
    use forge_connectors::gitlab::GitLabClient;
    use forge_connectors::jira::JiraClient;
    let need = |v: &Option<String>, what: &str| -> CommandResult<String> {
        v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).ok_or_else(|| CommandError::Invalid(format!("{what} manquant")))
    };
    let token = || async { state.secrets.get(&connection.secret_key()).await.map_err(|_| CommandError::Invalid("jeton absent : enregistrez-le d'abord".into())) };
    match connection.kind.as_str() {
        "local_folder" => {
            let path = std::path::PathBuf::from(need(&connection.path, "dossier")?);
            if !path.is_dir() {
                return Err(CommandError::Invalid(format!("dossier introuvable : {}", path.display())));
            }
            let n = std::fs::read_dir(&path).map(|d| d.count()).unwrap_or(0);
            let git = if path.join(".git").exists() { " · dépôt Git (outils git_* disponibles)" } else { "" };
            Ok(format!("Dossier accessible : {n} élément(s){git}"))
        }
        "file" => {
            let path = std::path::PathBuf::from(need(&connection.path, "fichier")?);
            let meta = std::fs::metadata(&path).map_err(|_| CommandError::Invalid(format!("fichier introuvable : {}", path.display())))?;
            if !meta.is_file() {
                return Err(CommandError::Invalid("ce chemin est un dossier : choisissez le type « Dossier local »".into()));
            }
            Ok(format!("Fichier accessible : {} Ko", meta.len().div_ceil(1024)))
        }
        "github" => {
            let repo = need(&connection.repo, "dépôt (propriétaire/dépôt)")?;
            let (owner, name) = repo.split_once('/').ok_or_else(|| CommandError::Invalid("format attendu : propriétaire/dépôt".into()))?;
            let full = GitHubClient::new("https://api.github.com", &token().await?, owner, name).ping().await?;
            Ok(format!("Dépôt accessible : {full}"))
        }
        "gitlab" => {
            let client = GitLabClient::new(&need(&connection.base_url, "URL")?, &token().await?, &need(&connection.project, "projet")?);
            Ok(format!("Projet accessible : {}", client.ping().await?))
        }
        "jira" => {
            let client = JiraClient::new(&need(&connection.base_url, "URL")?, &need(&connection.email, "e-mail")?, &token().await?);
            Ok(format!("Connecté en tant que {}", client.ping().await?))
        }
        other => Err(CommandError::Invalid(format!("type de connexion inconnu : {other}"))),
    }
}

// ---------------------------------------------------------------- options d'agent et interventions humaines

#[tauri::command]
pub async fn agent_options_get(state: State<'_, AppState>, agent_id: String) -> CommandResult<forge_core::models::AgentOptions> {
    Ok(state.db.agent_options(&agent_id).await?)
}

#[tauri::command]
pub async fn agent_options_set(state: State<'_, AppState>, agent_id: String, options: forge_core::models::AgentOptions) -> CommandResult<()> {
    let options = forge_core::models::AgentOptions { retries: options.retries.min(3), ..options };
    Ok(state.db.set_agent_options(&agent_id, &options).await?)
}

/// Questions et demandes de confirmation en attente (toutes exécutions).
#[tauri::command]
pub async fn human_pending(state: State<'_, AppState>) -> CommandResult<Vec<forge_orchestrator::HumanRequest>> {
    Ok(state.human.pending())
}

/// Répond à une demande : texte libre pour une question ; « approve » ou « deny: raison » pour une confirmation.
#[tauri::command]
pub async fn human_answer(state: State<'_, AppState>, id: String, answer: String) -> CommandResult<bool> {
    Ok(state.human.answer(&id, answer))
}

/// Débogueur : la prochaine exécution de ce pipeline s'arrêtera avant chaque agent (pas à pas).
#[tauri::command]
pub async fn debug_arm(pipeline_id: String) -> CommandResult<()> {
    forge_orchestrator::debug::arm(&pipeline_id);
    Ok(())
}

/// Indique si Docker répond (pour l'exécution des tests en bac à sable).
#[tauri::command]
pub async fn sandbox_status() -> CommandResult<String> {
    use forge_connectors::docker::{DockerSandbox, SandboxSpec};
    let sandbox = DockerSandbox::connect().map_err(|e| CommandError::Invalid(format!("Docker introuvable : {e}")))?;
    let dir = std::env::temp_dir();
    let spec = SandboxSpec {
        image: "alpine:3".into(),
        cmd: vec!["echo".into(), "ok".into()],
        workspace: dir,
        timeout: std::time::Duration::from_secs(120),
        memory_mb: 256,
        network: false,
    };
    let r = sandbox.run(&spec).await.map_err(|e| CommandError::Invalid(format!("Docker ne répond pas : {e}")))?;
    if r.exit_code == 0 { Ok("Docker fonctionne : un conteneur de test a tourné.".into()) } else { Err(CommandError::Invalid(format!("le conteneur de test a échoué : {}", r.output))) }
}

// ---------------------------------------------------------------- graphiques et pastilles

/// Coûts par jour, pipeline et agent, résultats par pipeline et économies (cache, compaction).
#[tauri::command]
pub async fn cost_insights(state: State<'_, AppState>, days: Option<i64>) -> CommandResult<forge_db::insights::CostInsights> {
    Ok(state.db.cost_insights(days.unwrap_or(30)).await?)
}

#[tauri::command]
pub async fn daily_stats(state: State<'_, AppState>, days: Option<i64>) -> CommandResult<Vec<forge_core::models::DailyStat>> {
    Ok(state.db.daily_stats(days.unwrap_or(30)).await?)
}

#[tauri::command]
pub async fn agent_badges(state: State<'_, AppState>) -> CommandResult<Vec<forge_core::models::AgentBadges>> {
    Ok(state.db.agent_badges().await?)
}

// ---------------------------------------------------------------- assistant

#[derive(serde::Deserialize)]
pub struct ChatTurn {
    pub role: String,
    pub content: String,
}

/// Envoie un message à l'Assistant (agent virtuel, outils de la plateforme + construction de pipelines).
/// `history` contient les échanges précédents ; l'exécution tourne en arrière-plan, suivie par son identifiant de tâche.
#[tauri::command]
pub async fn assistant_send(
    state: State<'_, AppState>,
    provider: forge_core::models::LlmProvider,
    model: String,
    history: Vec<ChatTurn>,
    message: String,
) -> CommandResult<Task> {
    if message.trim().is_empty() {
        return Err(CommandError::Invalid("le message est vide".into()));
    }
    if model.trim().is_empty() {
        return Err(CommandError::Invalid("choisissez un modèle".into()));
    }
    let mut input = String::new();
    if !history.is_empty() {
        input.push_str("# Conversation jusqu'ici\n");
        for t in history.iter().rev().take(24).collect::<Vec<_>>().into_iter().rev() {
            input.push_str(&format!("[{}]\n{}\n\n", if t.role == "user" { "Utilisateur" } else { "Assistant" }, t.content.chars().take(12_000).collect::<String>()));
        }
        input.push_str("# Nouveau message de l'utilisateur\n");
    }
    input.push_str(message.trim());
    let agent = Agent {
        id: forge_orchestrator::ASSISTANT_ID.into(),
        name: forge_orchestrator::ASSISTANT_NAME.into(),
        role: "Assistant de la plateforme".into(),
        system_prompt: forge_orchestrator::ASSISTANT_PROMPT.into(),
        provider,
        model: model.trim().to_owned(),
        temperature: 0.2,
        max_iterations: 150,
        pos_x: 0.0,
        pos_y: 0.0,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    let task = state.orchestrator.create_agent_task(&agent, "Assistant", &input).await?;
    let (orch, to_run) = (state.orchestrator.clone(), task.clone());
    tauri::async_runtime::spawn(async move {
        if let Err(e) = orch.execute_agent_task(&to_run, agent).await {
            tracing::error!(task = %to_run.id, error = %e, "assistant error");
        }
    });
    Ok(task)
}
