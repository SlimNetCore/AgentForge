use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_core::runtime::ToolRegistry;
use forge_core::secrets::SecretStore;
use forge_db::Db;
use forge_orchestrator::{LlmAgentExecutor, MessageBus, Orchestrator, ToolProvider};
use forge_rag::RagEngine;

/// Outils des connecteurs, reconstruits à chaque exécution d'agent depuis les réglages et le trousseau.
pub struct ConnectorTools {
    db: Db,
    secrets: SecretStore,
    default_workspace: PathBuf,
    /// Serveurs MCP connectés (processus gardés d'une exécution à l'autre).
    mcp: forge_connectors::mcp::McpManager,
}

impl ConnectorTools {
    async fn cfg(&self, key: &str) -> Option<serde_json::Value> {
        self.db.get_setting(key).await.ok().flatten()
    }
}

/// Dossier de travail des agents. Par défaut chaque exécution a son propre sous-dossier
/// (`runs/<tâche>`) pour que deux exécutions ne se marchent pas dessus ; avec un dossier
/// personnalisé (ex. un dépôt Git), l'isolation n'est active que si elle est demandée.
pub async fn workspace_dir(db: &Db, default: &Path, task_id: Option<&str>) -> PathBuf {
    let cfg = db.get_setting("workspace").await.ok().flatten();
    let custom = cfg.as_ref().and_then(|c| text(c, "path"));
    let isolate = cfg.as_ref().and_then(|c| c.get("isolate")).and_then(serde_json::Value::as_bool).unwrap_or(custom.is_none());
    let root = custom.map_or_else(|| default.to_path_buf(), PathBuf::from);
    match task_id {
        Some(t) if isolate => root.join("runs").join(t),
        _ => root,
    }
}

fn text(cfg: &serde_json::Value, key: &str) -> Option<String> {
    cfg.get(key).and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

#[async_trait::async_trait]
impl ToolProvider for ConnectorTools {
    async fn tools(&self, task_id: &str) -> ToolRegistry {
        self.build(Some(task_id)).await
    }
}

impl ConnectorTools {
    /// Outils disponibles ; sans tâche, dans la racine du dossier de travail (catalogue).
    pub async fn build(&self, task_id: Option<&str>) -> ToolRegistry {
        use forge_connectors::github::GitHubClient;
        use forge_connectors::gitlab::GitLabClient;
        use forge_connectors::jira::JiraClient;
        use forge_connectors::tools::ToolKit;
        use forge_connectors::workspace::Workspace;
        use forge_connectors::{GitForge, IssueTracker};
        use forge_core::secrets::connector_token;

        let mut reg = ToolRegistry::new();
        let path = workspace_dir(&self.db, &self.default_workspace, task_id).await;
        let workspace = match Workspace::create(&path).await {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "workspace unavailable; agents run without tools");
                return reg;
            }
        };

        let mut tracker: Option<Arc<dyn IssueTracker>> = None;
        if let (Some(c), Ok(t)) = (self.cfg("jira").await, self.secrets.get(&connector_token("jira")).await) {
            if let (Some(url), Some(email)) = (text(&c, "base_url"), text(&c, "email")) {
                tracker = Some(Arc::new(JiraClient::new(&url, &email, &t)));
            }
        }
        let mut forge: Option<Arc<dyn GitForge>> = None;
        let mut git_token = None;
        if let (Some(c), Ok(t)) = (self.cfg("gitlab").await, self.secrets.get(&connector_token("gitlab")).await) {
            if let (Some(url), Some(project)) = (text(&c, "base_url"), text(&c, "project")) {
                forge = Some(Arc::new(GitLabClient::new(&url, &t, &project)));
                git_token = Some(t);
            }
        }
        if forge.is_none() {
            if let (Some(c), Ok(t)) = (self.cfg("github").await, self.secrets.get(&connector_token("github")).await) {
                if let Some((owner, repo)) = text(&c, "repo").and_then(|r| r.split_once('/').map(|(o, r)| (o.to_owned(), r.to_owned()))) {
                    forge = Some(Arc::new(GitHubClient::new("https://api.github.com", &t, &owner, &repo)));
                    git_token = Some(t);
                }
            }
        }

        // Images (OpenAI), illustrations SVG et PDF : toujours disponibles ; la clé OpenAI n'est requise que pour `generate_image`.
        let openai_key = self.secrets.get(&forge_core::secrets::llm_key("openai")).await.ok();
        let image_model = self.cfg("image").await.and_then(|c| text(&c, "model"));
        forge_connectors::media::MediaKit::new(workspace.clone(), openai_key, image_model).register(&mut reg);

        ToolKit {
            workspace,
            tracker,
            forge,
            git_token,
            git_author: ("AgentForge".into(), "agentforge@localhost".into()),
            sandbox: None,
            test_image: String::new(),
        }
        .register(&mut reg);

        // Outils des serveurs MCP configurés dans les Paramètres.
        let servers: Vec<forge_connectors::mcp::McpServerConfig> = self
            .cfg("mcp_servers")
            .await
            .and_then(|c| c.get("servers").cloned())
            .and_then(|s| serde_json::from_value(s).ok())
            .unwrap_or_default();
        if !servers.is_empty() {
            self.mcp.register(&servers, &mut reg).await;
        }
        reg
    }
}

/// Nombre maximal de pipelines exécutés en parallèle.
const MAX_CONCURRENT_PIPELINES: usize = 4;

/// État partagé injecté dans les commandes Tauri.
pub struct AppState {
    pub db: Db,
    pub secrets: SecretStore,
    pub bus: MessageBus,
    pub orchestrator: Arc<Orchestrator>,
    pub rag: Arc<RagEngine>,
    /// Dossier de travail des agents quand aucun n'est réglé dans les Paramètres.
    pub default_workspace: PathBuf,
    /// Constructeur des outils des agents (catalogue pour l'interface).
    pub tools: Arc<ConnectorTools>,
}

impl AppState {
    pub async fn init(data_dir: &Path) -> anyhow::Result<Self> {
        let db = Db::open(&data_dir.join("agentforge.db")).await?;
        tracing::info!(dir = %data_dir.display(), "database ready");
        let orphans = db.fail_orphan_tasks().await?;
        if orphans > 0 {
            tracing::warn!(orphans, "tasks interrupted by the previous shutdown were marked as failed");
        }
        let secrets = SecretStore::new();
        let bus = MessageBus::default();
        // Les outils des connecteurs (Jira, Git…) seront enregistrés ici une fois configurés dans l'UI (phase 6).
        // Quotas saisis dans Paramètres (relus au démarrage).
        let quotas = db.get_setting("quotas").await?;
        let max_concurrent = quotas
            .as_ref()
            .and_then(|q| q.get("max_concurrent_pipelines"))
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n > 0)
            .unwrap_or(MAX_CONCURRENT_PIPELINES);
        let auto_approve_skills = quotas
            .as_ref()
            .and_then(|q| q.get("auto_approve_skills"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let tools = Arc::new(ConnectorTools { db: db.clone(), secrets: secrets.clone(), default_workspace: data_dir.join("workspace"), mcp: forge_connectors::mcp::McpManager::new() });
        let executor = LlmAgentExecutor {
            db: db.clone(),
            secrets: secrets.clone(),
            tools: ToolRegistry::new(),
            tool_provider: Some(tools.clone()),
            skills_dir: Some(data_dir.join("skills")),
            auto_approve_skills,
            bus: Some(bus.clone()),
        };
        let orchestrator = Orchestrator::new(db.clone(), Arc::new(executor), bus.clone(), max_concurrent);
        let rag = Arc::new(RagEngine::new(db.clone(), secrets.clone()));
        Ok(Self { db, secrets, bus, orchestrator, rag, default_workspace: data_dir.join("workspace"), tools })
    }
}
