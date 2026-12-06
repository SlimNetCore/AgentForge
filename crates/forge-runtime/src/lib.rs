//! Moteur d'AgentForge, indépendant de toute interface : outils des agents (connecteurs, MCP, connaissance),
//! orchestrateur et déclencheurs. L'application de bureau et le serveur `agentforge-server` s'appuient dessus.

pub mod auth;
pub mod commands;
pub mod email;
pub mod presence;
pub mod relay;
pub mod server;
pub mod slack;
pub mod team;
pub mod telemetry;
pub mod triggers;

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
    /// Recherche dans les bases de connaissance attribuées à l'agent.
    rag: Arc<RagEngine>,
}

impl ConnectorTools {
    async fn cfg(&self, key: &str) -> Option<serde_json::Value> {
        self.db.get_setting(key).await.ok().flatten()
    }
}

/// Dossier de travail des agents. Par défaut chaque exécution a son propre sous-dossier
/// (`runs/<tâche>`) pour que deux exécutions ne se marchent pas dessus ; avec un dossier
/// personnalisé (ex. un dépôt Git), l'isolation n'est active que si elle est demandée.
/// Un identifiant d'exécution sert de nom de dossier : lettres, chiffres, `-` et `_` seulement.
pub fn is_task_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub async fn workspace_dir(db: &Db, default: &Path, task_id: Option<&str>) -> PathBuf {
    let cfg = db.get_setting("workspace").await.ok().flatten();
    let custom = cfg.as_ref().and_then(|c| text(c, "path"));
    let isolate = cfg.as_ref().and_then(|c| c.get("isolate")).and_then(serde_json::Value::as_bool).unwrap_or(custom.is_none());
    let root = custom.map_or_else(|| default.to_path_buf(), PathBuf::from);
    match task_id {
        // Un identifiant qui n'en est pas un (chemin absolu, « .. ») déplacerait la racine : il est ignoré.
        Some(t) if isolate && is_task_id(t) => root.join("runs").join(t),
        _ => root,
    }
}

/// Connexion nommée, définie dans les Paramètres et attribuable à un ou plusieurs agents.
/// Son jeton éventuel est dans le trousseau (`connector:conn:<id>`), jamais ici.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Connection {
    pub id: String,
    pub name: String,
    /// `local_folder`, `file`, `github`, `gitlab` ou `jira`.
    pub kind: String,
    #[serde(default)]
    pub path: Option<String>,
    /// Pour `local_folder` : consultation seule (sinon c'est le dossier de travail de l'agent).
    #[serde(default)]
    pub read_only: bool,
    /// GitHub : `propriétaire/dépôt`.
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    /// GitLab : identifiant ou chemin du projet.
    #[serde(default)]
    pub project: Option<String>,
    /// Jira : e-mail du compte.
    #[serde(default)]
    pub email: Option<String>,
}

impl Connection {
    pub fn secret_key(&self) -> String {
        forge_core::secrets::connector_token(&format!("conn:{}", self.id))
    }
}

pub async fn load_connections(db: &Db) -> Vec<Connection> {
    db.get_setting("connections")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.get("items").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// Préfixe des entrées « serveur MCP » dans la liste des connexions d'un agent.
pub const MCP_PREFIX: &str = "mcp:";

fn text(cfg: &serde_json::Value, key: &str) -> Option<String> {
    cfg.get(key).and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

#[async_trait::async_trait]
impl ToolProvider for ConnectorTools {
    async fn tools(&self, task_id: &str, agent_id: &str) -> ToolRegistry {
        self.build(Some(task_id), Some(agent_id)).await
    }
}

impl ConnectorTools {
    /// Connexions attribuées à l'agent, dans l'ordre choisi (les connexions supprimées sont ignorées).
    async fn agent_connections(&self, agent_id: &str) -> Vec<Connection> {
        let ids = self.db.agent_connection_ids(agent_id).await.unwrap_or_default();
        if ids.is_empty() {
            return Vec::new();
        }
        let all = load_connections(&self.db).await;
        ids.iter().filter_map(|id| all.iter().find(|c| &c.id == id).cloned()).collect()
    }

    /// Outils disponibles. Sans tâche : racine du dossier de travail (catalogue). Un agent qui a ses
    /// propres connexions n'utilise qu'elles ; sinon ce sont les connecteurs globaux des Paramètres.
    pub async fn build(&self, task_id: Option<&str>, agent_id: Option<&str>) -> ToolRegistry {
        use forge_connectors::github::GitHubClient;
        use forge_connectors::gitlab::GitLabClient;
        use forge_connectors::jira::JiraClient;
        use forge_connectors::sources::Source;
        use forge_connectors::tools::ToolKit;
        use forge_connectors::workspace::Workspace;
        use forge_connectors::{GitForge, IssueTracker};
        use forge_core::secrets::connector_token;

        let mut reg = ToolRegistry::new();
        let own = match agent_id.filter(|id| !id.is_empty()) {
            Some(id) => self.agent_connections(id).await,
            None => Vec::new(),
        };

        let mut tracker: Option<Arc<dyn IssueTracker>> = None;
        let mut forge: Option<Arc<dyn GitForge>> = None;
        let mut git_token = None;
        let mut sources: Vec<Source> = Vec::new();
        let mut own_folder: Option<PathBuf> = None;

        if own.is_empty() {
            if let (Some(c), Ok(t)) = (self.cfg("jira").await, self.secrets.get(&connector_token("jira")).await)
                && let (Some(url), Some(email)) = (text(&c, "base_url"), text(&c, "email")) {
                    tracker = Some(Arc::new(JiraClient::new(&url, &email, &t)));
                }
            if let (Some(c), Ok(t)) = (self.cfg("gitlab").await, self.secrets.get(&connector_token("gitlab")).await)
                && let (Some(url), Some(project)) = (text(&c, "base_url"), text(&c, "project")) {
                    forge = Some(Arc::new(GitLabClient::new(&url, &t, &project)));
                    git_token = Some(t);
                }
            if forge.is_none()
                && let (Some(c), Ok(t)) = (self.cfg("github").await, self.secrets.get(&connector_token("github")).await)
                    && let Some((owner, repo)) = text(&c, "repo").and_then(|r| r.split_once('/').map(|(o, r)| (o.to_owned(), r.to_owned()))) {
                        forge = Some(Arc::new(GitHubClient::new("https://api.github.com", &t, &owner, &repo)));
                        git_token = Some(t);
                    }
        } else {
            for c in &own {
                let token = self.secrets.get(&c.secret_key()).await.ok();
                match c.kind.as_str() {
                    // Dossier modifiable : il devient le dossier de travail de l'agent (le premier l'emporte).
                    "local_folder" if !c.read_only => {
                        if own_folder.is_none() {
                            own_folder = c.path.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(PathBuf::from);
                        }
                    }
                    "local_folder" | "file" => {
                        if let Some(p) = c.path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                            sources.push(Source { name: c.name.clone(), path: PathBuf::from(p) });
                        }
                    }
                    "github" if forge.is_none() => {
                        if let (Some((owner, repo)), Some(t)) = (c.repo.as_deref().and_then(|r| r.trim().split_once('/')), token) {
                            forge = Some(Arc::new(GitHubClient::new("https://api.github.com", &t, owner, repo)));
                            git_token = Some(t);
                        }
                    }
                    "gitlab" if forge.is_none() => {
                        if let (Some(url), Some(project), Some(t)) = (c.base_url.as_deref(), c.project.as_deref(), token) {
                            forge = Some(Arc::new(GitLabClient::new(url.trim(), &t, project.trim())));
                            git_token = Some(t);
                        }
                    }
                    "jira" if tracker.is_none() => {
                        if let (Some(url), Some(email), Some(t)) = (c.base_url.as_deref(), c.email.as_deref(), token) {
                            tracker = Some(Arc::new(JiraClient::new(url.trim(), email.trim(), &t)));
                        }
                    }
                    _ => {}
                }
            }
        }

        let path = match own_folder {
            Some(p) => p,
            None => workspace_dir(&self.db, &self.default_workspace, task_id).await,
        };
        let workspace = match Workspace::create(&path).await {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "workspace unavailable; agents run without tools");
                return reg;
            }
        };
        forge_connectors::sources::register_sources(&mut reg, sources);

        // Images (OpenAI), illustrations SVG et PDF : toujours disponibles ; la clé OpenAI n'est requise que pour `generate_image`.
        let openai_key = self.secrets.get(&forge_core::secrets::llm_key("openai")).await.ok();
        let image_model = self.cfg("image").await.and_then(|c| text(&c, "model"));
        forge_connectors::media::MediaKit::new(workspace.clone(), openai_key, image_model).register(&mut reg);

        // Accès web : désactivé tant qu'il n'est pas activé dans les Paramètres (la recherche demande une clé Brave Search).
        if self.cfg("web").await.and_then(|c| c.get("enabled").and_then(serde_json::Value::as_bool)).unwrap_or(false) {
            let brave = self.secrets.get(&connector_token("brave")).await.ok();
            forge_connectors::web::register_web(&mut reg, brave);
        }

        // Exécution de commandes de test dans un conteneur Docker isolé (sans réseau), si activée et si Docker répond.
        let sandbox_cfg = self.cfg("sandbox").await;
        let sandbox_on = sandbox_cfg.as_ref().and_then(|c| c.get("enabled")).and_then(serde_json::Value::as_bool).unwrap_or(false);
        let sandbox = if sandbox_on { forge_connectors::docker::DockerSandbox::connect().ok().map(Arc::new) } else { None };
        let test_image = sandbox_cfg.as_ref().and_then(|c| text(c, "image")).unwrap_or_else(|| "ubuntu:24.04".to_owned());

        ToolKit {
            workspace,
            tracker,
            forge,
            git_token,
            git_author: ("AgentForge".into(), "agentforge@localhost".into()),
            sandbox,
            test_image,
        }
        .register(&mut reg);

        // Bases de connaissance de l'agent : il peut y chercher pendant son travail, pas seulement dans le chat.
        if let Some(id) = agent_id.filter(|id| !id.is_empty()) {
            let kbs = self.db.knowledge_bases_for_agent(id).await.unwrap_or_default();
            if !kbs.is_empty() {
                let names = kbs.iter().map(|k| k.name.as_str()).collect::<Vec<_>>().join(", ");
                let ids: Vec<String> = kbs.into_iter().map(|k| k.id).collect();
                reg.register(forge_rag::knowledge_search_tool(self.rag.clone(), ids, &names));
            }
        }

        // Outils des serveurs MCP configurés dans les Paramètres.
        let servers: Vec<forge_connectors::mcp::McpServerConfig> = self
            .cfg("mcp_servers")
            .await
            .and_then(|c| c.get("servers").cloned())
            .and_then(|s| serde_json::from_value(s).ok())
            .unwrap_or_default();
        if !servers.is_empty() {
            // Choix propre à l'agent : des entrées `mcp:<serveur>` parmi ses connexions (`mcp:-` = aucun).
            // Sans entrée, l'agent reçoit tous les serveurs configurés.
            let picked: Vec<String> = match agent_id.filter(|id| !id.is_empty()) {
                Some(id) => self.db.agent_connection_ids(id).await.unwrap_or_default().into_iter().filter_map(|c| c.strip_prefix(MCP_PREFIX).map(str::to_owned)).collect(),
                None => Vec::new(),
            };
            let allowed = if picked.is_empty() { None } else { Some(picked.as_slice()) };
            self.mcp.register_only(&servers, allowed, &mut reg).await;
        }
        reg
    }
}

/// Nombre maximal de pipelines exécutés en parallèle.
const MAX_CONCURRENT_PIPELINES: usize = 4;

/// Tout ce qu'il faut pour exécuter des pipelines : partagé par les commandes de l'application et par l'API du serveur.
pub struct Runtime {
    pub db: Db,
    pub secrets: SecretStore,
    pub bus: MessageBus,
    pub orchestrator: Arc<Orchestrator>,
    pub rag: Arc<RagEngine>,
    /// Dossier de travail des agents quand aucun n'est réglé dans les Paramètres.
    pub default_workspace: PathBuf,
    /// Dossier des données de l'application (base, sauvegardes, espace de travail).
    pub data_dir: PathBuf,
    /// Constructeur des outils des agents (catalogue pour l'interface).
    pub tools: Arc<ConnectorTools>,
    /// Questions et demandes de confirmation des agents en attente d'une réponse humaine.
    pub human: Arc<forge_orchestrator::HumanGate>,
    /// Relais de l'abonnement personnel des membres (espace d'équipe).
    pub relay: Arc<relay::RelayHub>,
}

/// Nombre de sauvegardes automatiques conservées.
const BACKUPS_KEPT: usize = 10;

/// Sauvegarde la base à chaque démarrage dans `sauvegardes/`, et ne garde que les plus récentes.
///
/// Une base vide n'est pas sauvegardée : elle n'a rien à protéger, et ses copies finiraient par chasser
/// les sauvegardes qui contiennent des données. Un échec est journalisé sans empêcher le démarrage.
async fn backup_database(db: &Db, data_dir: &Path, has_content: bool) {
    if !has_content {
        tracing::warn!("database has no agent and no pipeline: startup backup skipped, earlier backups are kept");
        return;
    }
    let dir = data_dir.join("sauvegardes");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!(error = %e, "backup folder could not be created");
        return;
    }
    let dest = dir.join(format!("agentforge-{}.db", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    match db.snapshot_into(&dest).await {
        Ok(()) => tracing::info!(file = %dest.display(), "database backed up"),
        Err(e) => {
            tracing::warn!(error = %e, "database backup failed");
            return;
        }
    }
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("agentforge-") && n.ends_with(".db")))
        .collect();
    // Le nom porte la date : l'ordre alphabétique est l'ordre chronologique.
    files.sort();
    let excess = files.len().saturating_sub(BACKUPS_KEPT);
    for old in files.into_iter().take(excess) {
        if let Err(e) = std::fs::remove_file(&old) {
            tracing::warn!(error = %e, file = %old.display(), "old backup could not be removed");
        }
    }
}

impl Runtime {
    /// Ouvre la base de `data_dir` (créée au besoin), la sauvegarde, et prépare l'orchestrateur.
    pub async fn init(data_dir: &Path) -> anyhow::Result<Self> {
        Self::init_with(data_dir, SecretStore::new()).await
    }

    /// Comme `init`, avec un autre magasin de secrets (fichier chiffré d'un serveur d'équipe).
    pub async fn init_with(data_dir: &Path, secrets: SecretStore) -> anyhow::Result<Self> {
        let db = Db::open(&data_dir.join("agentforge.db")).await?;
        let (agents, pipelines) = db.content_counts().await?;
        tracing::info!(dir = %data_dir.display(), agents, pipelines, "database ready");
        backup_database(&db, data_dir, agents + pipelines > 0).await;
        let orphans = db.fail_orphan_tasks().await?;
        if orphans > 0 {
            tracing::warn!(orphans, "tasks interrupted by the previous shutdown were marked as failed");
        }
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
        let rag = Arc::new(RagEngine::new(db.clone(), secrets.clone()));
        let tools = Arc::new(ConnectorTools {
            db: db.clone(),
            secrets: secrets.clone(),
            default_workspace: data_dir.join("workspace"),
            mcp: forge_connectors::mcp::McpManager::new(),
            rag: rag.clone(),
        });
        let human = forge_orchestrator::HumanGate::new(Some(bus.clone()));
        let relay = relay::RelayHub::new(db.clone());
        let executor = LlmAgentExecutor {
            db: db.clone(),
            secrets: secrets.clone(),
            tools: ToolRegistry::new(),
            tool_provider: Some(tools.clone()),
            skills_dir: Some(data_dir.join("skills")),
            auto_approve_skills,
            bus: Some(bus.clone()),
            human: Some(human.clone()),
            personal: Some(relay.clone()),
        };
        // Observabilité : chaque exécution terminée part vers le collecteur OpenTelemetry, s'il est configuré.
        telemetry::spawn(db.clone(), secrets.clone(), &bus);
        let orchestrator = Orchestrator::new(db.clone(), Arc::new(executor), bus.clone(), max_concurrent);
        Ok(Self { db, secrets, bus, orchestrator, rag, default_workspace: data_dir.join("workspace"), data_dir: data_dir.to_path_buf(), tools, human, relay })
    }
}
