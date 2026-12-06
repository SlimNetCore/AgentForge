//! Serveur autonome d'une application exportée par AgentForge : une page de chat, une API REST
//! et sa documentation Swagger, au-dessus des agents et des bases de connaissance embarqués.
//!
//! Tout est servi depuis l'exécutable (page, Swagger UI) : aucune connexion sortante n'est nécessaire
//! en dehors des appels au modèle de langage et au modèle d'embedding.

mod openapi;
mod widget;

pub use widget::WidgetConfig;

use std::convert::Infallible;
use std::path::Path;
use std::sync::Arc;

use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_core::llm::{client_for, ChatMessage, LlmClient};
use forge_core::models::Agent;
use forge_core::secrets::SecretStore;
use forge_db::Db;
use forge_rag::{ChatEvent, Citation, RagEngine};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc::unbounded_channel;

const CHAT_HTML: &str = include_str!("../assets/chat.html");
const CHAT_JS: &str = include_str!("../assets/chat.js");
const CHAT_CSS: &str = include_str!("../assets/chat.css");
const DOCS_HTML: &str = include_str!("../assets/docs.html");
const SWAGGER_JS: &[u8] = include_bytes!("../assets/swagger-ui-bundle.js");
const SWAGGER_CSS: &[u8] = include_bytes!("../assets/swagger-ui.css");

/// Nom du fichier de configuration écrit par l'export, à côté de l'exécutable.
pub const CONFIG_FILE: &str = "agentforge-app.json";

/// Configuration de l'application exportée.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Agent utilisé quand la requête n'en nomme pas.
    #[serde(default)]
    pub default_agent: Option<String>,
    #[serde(default = "default_port")]
    pub port: u16,
    /// Intégration dans d'autres applications (clé, origines, apparence).
    #[serde(default)]
    pub widget: WidgetConfig,
}

fn default_port() -> u16 {
    8787
}

impl Default for AppConfig {
    fn default() -> Self {
        Self { name: "AgentForge".into(), description: String::new(), default_agent: None, port: default_port(), widget: WidgetConfig::default() }
    }
}

impl AppConfig {
    /// Lit `agentforge-app.json` dans `dir` ; absent ou illisible : configuration par défaut.
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(CONFIG_FILE)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
}

struct Inner {
    db: Db,
    secrets: SecretStore,
    rag: RagEngine,
    config: AppConfig,
    /// Si présent, exigé sur toutes les routes `/api` (sauf l'état de santé).
    api_key: Option<String>,
    /// Origine autorisée pour les appels depuis un navigateur (`*` ou une URL).
    cors_origin: Option<String>,
    /// Modèle imposé (tests) ; sinon celui du fournisseur de l'agent.
    llm: Option<Arc<dyn LlmClient>>,
}

#[derive(Clone)]
pub struct ServeState(Arc<Inner>);

impl ServeState {
    pub fn new(db: Db, mut config: AppConfig, api_key: Option<String>, cors_origin: Option<String>) -> Self {
        let secrets = SecretStore::new();
        let rag = RagEngine::new(db.clone(), secrets.clone());
        config.widget = config.widget.normalized();
        let clean = |v: Option<String>| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        Self(Arc::new(Inner { db, secrets, rag, config, api_key: clean(api_key), cors_origin: clean(cors_origin), llm: None }))
    }

    /// Même état, avec un modèle de langage imposé à la place de celui du fournisseur.
    #[cfg(test)]
    fn with_llm(db: Db, mut config: AppConfig, llm: Arc<dyn LlmClient>) -> Self {
        config.widget = config.widget.normalized();
        let secrets = SecretStore::new();
        let rag = RagEngine::new(db.clone(), secrets.clone());
        Self(Arc::new(Inner { db, secrets, rag, config, api_key: None, cors_origin: None, llm: Some(llm) }))
    }

    /// Client du modèle de l'agent. Clé absente ou fournisseur injoignable : erreur 502.
    async fn llm(&self, agent: &Agent) -> Result<Arc<dyn LlmClient>, ApiError> {
        match &self.0.llm {
            Some(llm) => Ok(llm.clone()),
            None => Ok(Arc::from(client_for(agent.provider, &self.0.secrets).await?)),
        }
    }

    /// Agent demandé (identifiant ou nom), sinon l'agent par défaut, sinon le premier.
    async fn agent(&self, wanted: Option<&str>) -> Result<Agent, ApiError> {
        let agents = self.0.db.list_agents().await?;
        let wanted = wanted.map(str::trim).filter(|w| !w.is_empty());
        let pick = |key: &str| agents.iter().find(|a| a.id == key || a.name.eq_ignore_ascii_case(key)).cloned();
        match wanted {
            Some(w) => pick(w).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("agent inconnu : {w}"))),
            None => self
                .0
                .config
                .default_agent
                .as_deref()
                .and_then(pick)
                .or_else(|| agents.first().cloned())
                .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "cette application ne contient aucun agent".into())),
        }
    }
}

/// Erreur renvoyée en JSON : `{"error": "…"}`.
pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<forge_db::DbError> for ApiError {
    fn from(e: forge_db::DbError) -> Self {
        let status = if matches!(e, forge_db::DbError::NotFound { .. }) { StatusCode::NOT_FOUND } else { StatusCode::INTERNAL_SERVER_ERROR };
        Self(status, e.to_string())
    }
}

impl From<forge_rag::RagError> for ApiError {
    fn from(e: forge_rag::RagError) -> Self {
        // Modèle de langage ou d'embedding injoignable, clé absente… : la panne est en amont.
        Self(StatusCode::BAD_GATEWAY, e.to_string())
    }
}

impl From<forge_core::error::CoreError> for ApiError {
    fn from(e: forge_core::error::CoreError) -> Self {
        Self(StatusCode::BAD_GATEWAY, e.to_string())
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

// ---------------------------------------------------------------- modèles de l'API

#[derive(Serialize)]
struct KbInfo {
    id: String,
    name: String,
    embedding_model: String,
    files: i64,
    chunks: i64,
}

#[derive(Serialize)]
struct AgentInfo {
    id: String,
    name: String,
    role: String,
    provider: String,
    model: String,
    knowledge_bases: Vec<KbInfo>,
}

#[derive(Deserialize)]
struct Turn {
    /// `user` ou `assistant`.
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct ChatBody {
    /// Identifiant ou nom de l'agent ; absent : agent par défaut.
    #[serde(default)]
    agent: Option<String>,
    question: String,
    #[serde(default)]
    history: Vec<Turn>,
    /// Fichiers (chemins exacts) auxquels limiter la recherche ; vide : tous.
    #[serde(default)]
    files: Vec<String>,
    /// Bases à interroger parmi celles de l'agent ; vide : toutes. Jamais plus larges que l'accès de l'agent.
    #[serde(default)]
    kbs: Vec<String>,
    /// Plus d'extraits pour cette question.
    #[serde(default)]
    wide: bool,
    /// Re-classe les extraits avec le modèle (une requête de plus).
    #[serde(default)]
    rerank: bool,
}

#[derive(Serialize)]
struct ChatReply {
    agent: String,
    answer: String,
    citations: Vec<Citation>,
}

#[derive(Deserialize)]
struct SearchBody {
    #[serde(default)]
    agent: Option<String>,
    query: String,
    #[serde(default)]
    k: Option<usize>,
}

#[derive(Serialize)]
struct SearchHit {
    path: String,
    start_line: i64,
    end_line: i64,
    content: String,
    /// Distance entre vecteurs normalisés : plus petit = plus proche.
    distance: f64,
    knowledge_base_id: String,
}

impl ChatBody {
    fn scope(&self) -> forge_rag::ChatScope<'_> {
        forge_rag::ChatScope { files: &self.files, wide: self.wide, kbs: &self.kbs, rerank: self.rerank }
    }
}

fn history(turns: Vec<Turn>) -> Vec<ChatMessage> {
    turns
        .into_iter()
        .filter(|t| !t.content.trim().is_empty())
        .map(|t| if t.role.eq_ignore_ascii_case("assistant") { ChatMessage::assistant(t.content, Vec::new()) } else { ChatMessage::user(t.content) })
        .collect()
}

fn question(q: &str) -> Result<String, ApiError> {
    let q = q.trim();
    if q.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "le champ « question » est vide".into()));
    }
    Ok(q.to_owned())
}

// ---------------------------------------------------------------- routes

async fn health(State(s): State<ServeState>) -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "name": s.0.config.name, "version": env!("CARGO_PKG_VERSION") }))
}

async fn info(State(s): State<ServeState>) -> ApiResult<serde_json::Value> {
    let default = s.agent(None).await.ok().map(|a| a.id);
    Ok(Json(json!({
        "name": s.0.config.name,
        "description": s.0.config.description,
        "default_agent": default,
        "version": env!("CARGO_PKG_VERSION"),
        "widget": s.0.config.widget.public(),
    })))
}

async fn kb_infos(s: &ServeState, kbs: Vec<forge_core::models::KnowledgeBase>) -> Result<Vec<KbInfo>, ApiError> {
    let mut out = Vec::with_capacity(kbs.len());
    for kb in kbs {
        let (files, chunks) = s.0.db.kb_stats(&kb.id).await?;
        out.push(KbInfo { id: kb.id, name: kb.name, embedding_model: kb.embedding_model, files, chunks });
    }
    Ok(out)
}

async fn agents(State(s): State<ServeState>) -> ApiResult<Vec<AgentInfo>> {
    let mut out = Vec::new();
    for a in s.0.db.list_agents().await? {
        let kbs = s.0.db.knowledge_bases_for_agent(&a.id).await?;
        out.push(AgentInfo {
            knowledge_bases: kb_infos(&s, kbs).await?,
            id: a.id,
            name: a.name,
            role: a.role,
            provider: a.provider.as_str().to_owned(),
            model: a.model,
        });
    }
    Ok(Json(out))
}

/// Fichiers indexés que l'agent peut interroger (pour le filtre du chat).
async fn agent_files(State(s): State<ServeState>, UrlPath(id): UrlPath<String>) -> ApiResult<Vec<String>> {
    let agent = s.agent(Some(&id)).await?;
    let kb_ids: Vec<String> = s.0.db.knowledge_bases_for_agent(&agent.id).await?.into_iter().map(|k| k.id).collect();
    Ok(Json(s.0.rag.list_files(&kb_ids).await?))
}

async fn knowledge(State(s): State<ServeState>) -> ApiResult<Vec<KbInfo>> {
    let kbs = s.0.db.list_knowledge_bases().await?;
    Ok(Json(kb_infos(&s, kbs).await?))
}

/// Réindexe une base depuis sa source (dossier ou dépôt accessible depuis cette machine).
async fn reindex(State(s): State<ServeState>, UrlPath(id): UrlPath<String>) -> ApiResult<forge_rag::IndexReport> {
    s.0.db.get_knowledge_base(&id).await?;
    Ok(Json(s.0.rag.index(&id).await?))
}

async fn search(State(s): State<ServeState>, Json(body): Json<SearchBody>) -> ApiResult<Vec<SearchHit>> {
    let query = body.query.trim();
    if query.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "le champ « query » est vide".into()));
    }
    let agent = s.agent(body.agent.as_deref()).await?;
    let kb_ids: Vec<String> = s.0.db.knowledge_bases_for_agent(&agent.id).await?.into_iter().map(|k| k.id).collect();
    let hits = s.0.rag.search(&kb_ids, query, body.k.unwrap_or(6).clamp(1, 50)).await?;
    Ok(Json(
        hits.into_iter()
            .map(|h| SearchHit { path: h.path, start_line: h.start_line, end_line: h.end_line, content: h.content, distance: h.distance, knowledge_base_id: h.kb_id })
            .collect(),
    ))
}

async fn chat(State(s): State<ServeState>, Json(mut body): Json<ChatBody>) -> ApiResult<ChatReply> {
    let q = question(&body.question)?;
    let agent = s.agent(body.agent.as_deref()).await?;
    let llm = s.llm(&agent).await?;
    let (tx, mut rx) = unbounded_channel::<ChatEvent>();
    let answer = s.0.rag.chat_stream(&agent, llm.as_ref(), history(std::mem::take(&mut body.history)), &q, body.scope(), &tx).await?;
    drop(tx);
    let mut citations = Vec::new();
    while let Some(event) = rx.recv().await {
        if let ChatEvent::Sources { citations: c } = event {
            citations = c;
        }
    }
    Ok(Json(ChatReply { agent: agent.name, answer, citations }))
}

fn sse_event(event: &ChatEvent) -> Event {
    let name = match event {
        ChatEvent::Rewritten { .. } => "rewritten",
        ChatEvent::Sources { .. } => "sources",
        ChatEvent::Delta { .. } => "delta",
        ChatEvent::Done {} => "done",
        ChatEvent::Error { .. } => "error",
    };
    Event::default().event(name).data(serde_json::to_string(event).unwrap_or_else(|_| "{}".into()))
}

/// Même échange que `/api/chat`, en flux : `sources`, puis des `delta`, puis `done` (ou `error`).
async fn chat_stream(State(s): State<ServeState>, Json(mut body): Json<ChatBody>) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let q = question(&body.question)?;
    let agent = s.agent(body.agent.as_deref()).await?;
    // Clé absente ou fournisseur inconnu : l'erreur part en réponse HTTP, avant l'ouverture du flux.
    let llm = s.llm(&agent).await?;
    let (tx, rx) = unbounded_channel::<ChatEvent>();
    let turns = history(std::mem::take(&mut body.history));
    tokio::spawn(async move {
        // L'erreur éventuelle est déjà envoyée dans le flux par `chat_stream`.
        let _ = s.0.rag.chat_stream(&agent, llm.as_ref(), turns, &q, body.scope(), &tx).await;
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|event| (Ok(sse_event(&event)), rx)) });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

async fn openapi_json(State(s): State<ServeState>) -> Json<serde_json::Value> {
    Json(openapi::spec(&s.0.config, s.0.api_key.is_some()))
}

fn asset(content_type: &'static str, bytes: &'static [u8]) -> Response {
    ([(header::CONTENT_TYPE, content_type), (header::CACHE_CONTROL, "public, max-age=86400")], bytes).into_response()
}

// ---------------------------------------------------------------- garde-fous

fn same(a: &str, b: &str) -> bool {
    // Comparaison sans sortie anticipée, pour ne pas renseigner sur la clé par le temps de réponse.
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn require_key(State(s): State<ServeState>, req: Request, next: Next) -> Response {
    let Some(expected) = s.0.api_key.as_deref() else { return next.run(req).await };
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }
    let headers = req.headers();
    let given = widget::header(headers, "x-api-key").or_else(|| widget::header(headers, "authorization").and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer "))));
    if given.is_some_and(|g| same(g, expected)) {
        return next.run(req).await;
    }
    // Clé de widget : le chat seulement, depuis le serveur lui-même ou une origine déclarée.
    let widget_key = s.0.config.widget.key.as_deref();
    let widget_ok = matches!((widget_key, widget::header(headers, "x-widget-key")), (Some(wk), Some(sent)) if same(sent, wk));
    if widget_ok {
        if !widget::widget_path(req.uri().path()) {
            return ApiError(StatusCode::FORBIDDEN, "la clé de widget n'ouvre que le chat".into()).into_response();
        }
        let origin_ok = widget::header(headers, "origin").is_none_or(|o| widget::origin_allowed(o, widget::header(headers, "host"), &s.0.config.widget.origins));
        if !origin_ok {
            return ApiError(StatusCode::FORBIDDEN, "origine non autorisée pour ce widget".into()).into_response();
        }
        return next.run(req).await;
    }
    ApiError(StatusCode::UNAUTHORIZED, "clé d'API absente ou invalide (en-tête X-API-Key ou Authorization: Bearer)".into()).into_response()
}

async fn cors(State(s): State<ServeState>, req: Request, next: Next) -> Response {
    // Origine renvoyée : celle de la requête si elle est déclarée pour le widget, sinon le réglage global.
    let request_origin = widget::header(req.headers(), "origin").map(str::to_owned);
    let declared = request_origin.as_deref().filter(|o| s.0.config.widget.origins.iter().any(|a| a.eq_ignore_ascii_case(o.trim_end_matches('/'))));
    let allow = declared.map(str::to_owned).or_else(|| s.0.cors_origin.clone());
    let Some(origin) = allow.as_deref().and_then(|o| HeaderValue::from_str(o).ok()) else { return next.run(req).await };
    let preflight = req.method() == Method::OPTIONS;
    let mut res = if preflight { StatusCode::NO_CONTENT.into_response() } else { next.run(req).await };
    let headers = res.headers_mut();
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, OPTIONS"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type, authorization, x-api-key, x-widget-key"));
    res
}

fn page(html: &'static str, frame: HeaderValue) -> Response {
    ([(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8")), (header::CONTENT_SECURITY_POLICY, frame)], html).into_response()
}

/// Routes de l'application : page de chat, API et documentation.
pub fn router(state: ServeState) -> Router {
    let protected = Router::new()
        .route("/api/info", get(info))
        .route("/api/agents", get(agents))
        .route("/api/agents/{id}/files", get(agent_files))
        .route("/api/knowledge", get(knowledge))
        .route("/api/knowledge/{id}/index", post(reindex))
        .route("/api/search", post(search))
        .route("/api/chat", post(chat))
        .route("/api/chat/stream", post(chat_stream))
        .layer(middleware::from_fn_with_state(state.clone(), require_key));

    let embed_policy = widget::frame_policy(&state.0.config.widget.origins);
    let public_config = widget::script(&state.0.config.widget.public());
    let own_policy = HeaderValue::from_static("frame-ancestors 'self'");
    Router::new()
        .route("/", get(move || { let p = own_policy.clone(); async move { page(CHAT_HTML, p) } }))
        .route("/embed", get(move || { let p = embed_policy.clone(); async move { page(CHAT_HTML, p) } }))
        .route("/widget.js", get(move || { let js = public_config.clone(); async move { ([(header::CONTENT_TYPE, "application/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], js) } }))
        .route("/assets/chat.js", get(|| async { ([(header::CONTENT_TYPE, "application/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], CHAT_JS) }))
        .route("/assets/chat.css", get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], CHAT_CSS) }))
        .route("/docs", get(|| async { Html(DOCS_HTML) }))
        .route("/docs/swagger-ui-bundle.js", get(|| async { asset("application/javascript; charset=utf-8", SWAGGER_JS) }))
        .route("/docs/swagger-ui.css", get(|| async { asset("text/css; charset=utf-8", SWAGGER_CSS) }))
        .route("/openapi.json", get(openapi_json))
        .route("/api/health", get(health))
        .merge(protected)
        .layer(middleware::from_fn_with_state(state.clone(), cors))
        .with_state(state)
}

/// Ouvre la base de `data_dir` et sert l'application jusqu'à l'arrêt du processus.
pub async fn serve(app_dir: &Path, data_dir: &Path, host: &str, port: Option<u16>) -> anyhow::Result<()> {
    let config = AppConfig::load(app_dir);
    let port = port.unwrap_or(config.port);
    let db_path = data_dir.join("agentforge.db");
    anyhow::ensure!(db_path.is_file(), "base introuvable : {} (lancez le serveur depuis le dossier exporté, ou passez --data)", db_path.display());
    let db = Db::open(&db_path).await?;
    let state = ServeState::new(db, config.clone(), std::env::var("AGENTFORGE_API_KEY").ok(), std::env::var("AGENTFORGE_CORS_ORIGIN").ok());
    let protected = state.0.api_key.is_some();
    let listener = tokio::net::TcpListener::bind((host, port)).await.map_err(|e| anyhow::anyhow!("impossible d'écouter sur {host}:{port} : {e}"))?;
    let shown = if host == "0.0.0.0" { "localhost" } else { host };
    println!("{} est prêt.", config.name);
    println!("  Chat           : http://{shown}:{port}/");
    println!("  Documentation  : http://{shown}:{port}/docs");
    println!("  OpenAPI        : http://{shown}:{port}/openapi.json");
    println!("  API protégée   : {}", if protected { "oui (AGENTFORGE_API_KEY)" } else { "non — définissez AGENTFORGE_API_KEY avant d'exposer ce serveur" });
    axum::serve(listener, router(state)).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
