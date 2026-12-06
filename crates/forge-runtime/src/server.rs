//! API HTTP du mode serveur : lancer des pipelines, suivre les exécutions, répondre aux validations.
//! Elle remplace l'interface quand AgentForge tourne sur un serveur ou dans un conteneur.

use std::sync::Arc;

use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_core::models::{AgentStep, Pipeline, Task};
use forge_orchestrator::HumanDecision;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::commands::Permission;
use crate::Runtime;

#[derive(Clone)]
pub struct ServerState {
    pub runtime: Arc<Runtime>,
    /// Clé exigée sur toutes les routes sauf l'état de santé.
    pub api_key: Option<String>,
    /// Jeton exigé pour créer le premier compte de l'espace d'équipe.
    pub setup_token: Option<String>,
    pub limiter: Arc<crate::auth::LoginLimiter>,
    /// Dossier de l'interface compilée, servie au navigateur.
    pub ui_dir: Option<std::path::PathBuf>,
    /// Interdire les commandes sur la machine hôte dès que l'espace a des comptes (voir `forge_core::policy`).
    pub lock_host_commands: bool,
    /// Qui est connecté à l'espace, et où (en mémoire).
    pub presence: Arc<crate::presence::PresenceHub>,
}

impl ServerState {
    pub fn new(runtime: Arc<Runtime>, api_key: Option<String>) -> Self {
        Self { runtime, api_key, setup_token: None, limiter: Arc::default(), ui_dir: None, lock_host_commands: false, presence: Arc::default() }
    }
}

/// Erreur renvoyée en JSON : `{"error": "…"}`.
pub struct ApiError(pub StatusCode, pub String);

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

impl From<forge_orchestrator::OrchestratorError> for ApiError {
    fn from(e: forge_orchestrator::OrchestratorError) -> Self {
        use forge_orchestrator::OrchestratorError as E;
        match e {
            E::Db(db) => db.into(),
            E::Disabled(_) | E::InvalidGraph(_) => Self(StatusCode::CONFLICT, e.to_string()),
            other => Self(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

fn same(a: &str, b: &str) -> bool {
    // Comparaison sans sortie anticipée, pour ne pas renseigner sur la clé par le temps de réponse.
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn require_key(State(s): State<ServerState>, req: Request, next: Next) -> Response {
    // Un membre connecté agit ici avec son rôle : lire pour consulter, lancer pour le reste.
    let token = crate::team::bearer(req.headers()).to_owned();
    if let Ok(caller) = crate::team::authenticate(&s, &token).await {
        let needed = if req.method() == axum::http::Method::GET { Permission::Read } else { Permission::Run };
        return if caller.allows(needed) { next.run(req).await } else { ApiError(StatusCode::FORBIDDEN, format!("votre rôle ({}) ne permet pas cette action", caller.role.as_str())).into_response() };
    }
    let Some(expected) = s.api_key.as_deref() else {
        // Sans clé (serveur joignable de la machine seulement) : ouvert tant que l'espace n'a pas de compte.
        return match s.runtime.db.user_count().await {
            Ok(0) => next.run(req).await,
            _ => ApiError(StatusCode::UNAUTHORIZED, "connexion requise : cet espace a des comptes (jeton de session ou clé d'API)".into()).into_response(),
        };
    };
    let allowed = {
        let header_value = |name: &str| req.headers().get(name).and_then(|v| v.to_str().ok()).map(str::trim);
        let given = header_value("x-api-key").or_else(|| header_value("authorization").and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer "))));
        given.is_some_and(|g| same(g, expected))
    };
    if allowed {
        next.run(req).await
    } else {
        ApiError(StatusCode::UNAUTHORIZED, "clé d'API absente ou invalide (en-tête X-API-Key ou Authorization: Bearer)".into()).into_response()
    }
}

async fn health(State(s): State<ServerState>) -> Json<Value> {
    let (agents, pipelines) = s.runtime.db.content_counts().await.unwrap_or((0, 0));
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION"), "agents": agents, "pipelines": pipelines }))
}

/// Qui appelle : un membre connecté (ses accès comptent), ou la clé d'API / l'application locale (tout est visible).
async fn caller_of(s: &ServerState, headers: &axum::http::HeaderMap) -> Option<crate::commands::Caller> {
    crate::team::authenticate(s, crate::team::bearer(headers)).await.ok()
}

/// Les pipelines que l'appelant ne voit pas (réservés à d'autres membres).
async fn hidden_for(s: &ServerState, headers: &axum::http::HeaderMap) -> Result<std::collections::HashSet<String>, ApiError> {
    let Some(caller) = caller_of(s, headers).await else { return Ok(Default::default()) };
    crate::commands::access::hidden(&s.runtime, &caller).await.map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn pipelines(State(s): State<ServerState>, headers: axum::http::HeaderMap) -> ApiResult<Vec<Pipeline>> {
    let hidden = hidden_for(&s, &headers).await?;
    let mut list = s.runtime.db.list_pipelines().await?;
    list.retain(|p| !hidden.contains(&p.id));
    Ok(Json(list))
}

/// Pipeline désigné par son identifiant ou, à défaut, par son nom.
async fn find_pipeline(s: &ServerState, key: &str) -> Result<Pipeline, ApiError> {
    let all = s.runtime.db.list_pipelines().await?;
    all.iter()
        .find(|p| p.id == key)
        .or_else(|| all.iter().find(|p| p.name.eq_ignore_ascii_case(key)))
        .cloned()
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("pipeline inconnu : {key}")))
}

#[derive(Deserialize)]
struct RunBody {
    /// Consigne donnée au pipeline.
    #[serde(default)]
    input: String,
    #[serde(default)]
    title: Option<String>,
    /// `true` : la réponse n'arrive qu'à la fin de l'exécution, avec son résultat.
    #[serde(default)]
    wait: bool,
}

/// Lance un pipeline. Par défaut la réponse (202) est immédiate : suivez l'exécution avec `GET /api/tasks/{id}`.
async fn run(State(s): State<ServerState>, headers: axum::http::HeaderMap, UrlPath(key): UrlPath<String>, Json(body): Json<RunBody>) -> Result<Response, ApiError> {
    let pipeline = find_pipeline(&s, &key).await?;
    // Un pipeline réservé à d'autres est « inconnu », comme s'il n'existait pas.
    if hidden_for(&s, &headers).await?.contains(&pipeline.id) {
        return Err(ApiError(StatusCode::NOT_FOUND, format!("pipeline inconnu : {key}")));
    }
    let title = body.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).map_or_else(|| format!("API · {}", pipeline.name), str::to_owned);
    let orch = s.runtime.orchestrator.clone();
    let task = orch.create_task(&pipeline.id, &title, None, &body.input).await?;
    if body.wait {
        // L'échec d'un agent est un résultat, pas une erreur du serveur : il se lit dans le statut de la tâche.
        if let Err(e) = orch.execute_task(&task).await {
            tracing::warn!(task = %task.id, error = %e, "task ended with an error");
        }
        return Ok(Json(s.runtime.db.get_task(&task.id).await?).into_response());
    }
    let to_run = task.clone();
    tokio::spawn(async move {
        if let Err(e) = orch.execute_task(&to_run).await {
            tracing::error!(task = %to_run.id, error = %e, "task execution error");
        }
    });
    Ok((StatusCode::ACCEPTED, Json(task)).into_response())
}

#[derive(Deserialize)]
struct ListQuery {
    limit: Option<i64>,
}

/// Identifiant du membre qui appelle (vide : clé d'API ou appel anonyme), pour les tâches des conversations de l'Assistant.
async fn viewer(s: &ServerState, headers: &axum::http::HeaderMap) -> String {
    match crate::team::authenticate(s, crate::team::bearer(headers)).await {
        Ok(caller) => caller.user_id.unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// Une tâche d'une conversation de l'Assistant ne se lit (ou ne se pilote) que selon le droit de sa conversation.
async fn task_access(s: &ServerState, headers: &axum::http::HeaderMap, id: &str, write: bool) -> Result<(), ApiError> {
    task_visible(s, headers, id).await?;
    crate::commands::lab::ensure_task_access(&s.runtime, &viewer(s, headers).await, id, write).await.map_err(|e| ApiError(StatusCode::FORBIDDEN, e.to_string()))
}

/// L'exécution d'un pipeline réservé à d'autres est « introuvable » pour l'appelant.
async fn task_visible(s: &ServerState, headers: &axum::http::HeaderMap, id: &str) -> Result<(), ApiError> {
    let hidden = hidden_for(s, headers).await?;
    if !hidden.is_empty() && s.runtime.db.pipeline_of(forge_db::access::PipelineChild::Task, id).await?.is_some_and(|p| hidden.contains(&p)) {
        return Err(ApiError(StatusCode::NOT_FOUND, format!("task not found: {id}")));
    }
    Ok(())
}

async fn tasks(State(s): State<ServerState>, headers: axum::http::HeaderMap, Query(q): Query<ListQuery>) -> ApiResult<Vec<Task>> {
    let mut list = s.runtime.db.list_tasks(q.limit.unwrap_or(50).clamp(1, 500)).await?;
    let hidden_pipelines = hidden_for(&s, &headers).await?;
    list.retain(|t| !t.pipeline_id.as_ref().is_some_and(|p| hidden_pipelines.contains(p)));
    let hidden = s.runtime.db.assistant_foreign_tasks(&viewer(&s, &headers).await).await?;
    list.retain(|t| !hidden.contains(&t.id));
    Ok(Json(list))
}

async fn task(State(s): State<ServerState>, headers: axum::http::HeaderMap, UrlPath(id): UrlPath<String>) -> Result<Json<Task>, ApiError> {
    task_access(&s, &headers, &id, false).await?;
    Ok(Json(s.runtime.db.get_task(&id).await?))
}

async fn steps(State(s): State<ServerState>, headers: axum::http::HeaderMap, UrlPath(id): UrlPath<String>) -> Result<Json<Vec<AgentStep>>, ApiError> {
    task_access(&s, &headers, &id, false).await?;
    s.runtime.db.get_task(&id).await?;
    Ok(Json(s.runtime.db.list_steps(&id).await?))
}

async fn cancel(State(s): State<ServerState>, headers: axum::http::HeaderMap, UrlPath(id): UrlPath<String>) -> Result<Json<Value>, ApiError> {
    task_access(&s, &headers, &id, true).await?;
    s.runtime.db.get_task(&id).await?;
    Ok(Json(json!({ "cancelled": s.runtime.orchestrator.cancel(&id) })))
}

#[derive(Deserialize, Default)]
struct ResumeBody {
    /// Rejoue cet agent et ceux qui en dépendent ; sinon seuls les agents non terminés tournent.
    #[serde(default)]
    from_agent_id: Option<String>,
}

async fn resume(State(s): State<ServerState>, headers: axum::http::HeaderMap, UrlPath(id): UrlPath<String>, body: Option<Json<ResumeBody>>) -> Result<Response, ApiError> {
    task_access(&s, &headers, &id, true).await?;
    s.runtime.db.get_task(&id).await?;
    if s.runtime.orchestrator.is_running(&id) {
        return Err(ApiError(StatusCode::CONFLICT, "cette exécution est déjà en cours".into()));
    }
    let from = body.and_then(|Json(b)| b.from_agent_id);
    let orch = s.runtime.orchestrator.clone();
    let task_id = id.clone();
    tokio::spawn(async move {
        if let Err(e) = orch.resume_task(&task_id, from.as_deref()).await {
            tracing::error!(task = %task_id, error = %e, "task resume error");
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "resumed": id }))).into_response())
}

/// Ce qui attend une personne : validations de liens et questions (ou demandes d'accord) des agents.
async fn approvals(State(s): State<ServerState>, headers: axum::http::HeaderMap) -> ApiResult<Value> {
    let hidden = hidden_for(&s, &headers).await?;
    let (mut validations, mut questions) = (s.runtime.orchestrator.pending_approvals(), s.runtime.human.pending());
    if !hidden.is_empty() {
        let keep = |task: &str| {
            let hidden = hidden.clone();
            let db = s.runtime.db.clone();
            let task = task.to_owned();
            async move { !db.pipeline_of(forge_db::access::PipelineChild::Task, &task).await.ok().flatten().is_some_and(|p| hidden.contains(&p)) }
        };
        let mut ok = Vec::new();
        for v in &validations {
            ok.push(keep(&v.task_id).await);
        }
        let mut it = ok.into_iter();
        validations.retain(|_| it.next().unwrap_or(true));
        let mut ok = Vec::new();
        for q in &questions {
            ok.push(keep(&q.task_id).await);
        }
        let mut it = ok.into_iter();
        questions.retain(|_| it.next().unwrap_or(true));
    }
    Ok(Json(json!({ "validations": validations, "questions": questions })))
}

#[derive(Deserialize)]
struct DecideBody {
    approve: bool,
    #[serde(default)]
    edited: Option<String>,
    #[serde(default)]
    feedback: Option<String>,
}

async fn decide(State(s): State<ServerState>, headers: axum::http::HeaderMap, UrlPath((task_id, from_agent_id)): UrlPath<(String, String)>, Json(body): Json<DecideBody>) -> ApiResult<Value> {
    task_visible(&s, &headers, &task_id).await?;
    let decision = if body.approve { HumanDecision::Approve { edited: body.edited } } else { HumanDecision::Reject { feedback: body.feedback.unwrap_or_default() } };
    if s.runtime.orchestrator.decide(&task_id, &from_agent_id, decision) {
        Ok(Json(json!({ "decided": true })))
    } else {
        Err(ApiError(StatusCode::NOT_FOUND, "aucune validation en attente pour cette exécution et cet agent".into()))
    }
}

#[derive(Deserialize)]
struct AnswerBody {
    answer: String,
}

async fn answer(State(s): State<ServerState>, headers: axum::http::HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<AnswerBody>) -> ApiResult<Value> {
    // Une demande de l'Assistant ne se règle que par le membre dont c'est la conversation, quelle que soit la route.
    let user_id = match crate::team::authenticate(&s, crate::team::bearer(&headers)).await {
        Ok(caller) => caller.user_id.unwrap_or_default(),
        Err(_) => String::new(),
    };
    if let Some(task) = s.runtime.human.pending().into_iter().find(|r| r.id == id).map(|r| r.task_id) {
        task_visible(&s, &headers, &task).await?;
    }
    crate::commands::lab::ensure_may_answer(&s.runtime, &user_id, &id).await.map_err(|e| ApiError(StatusCode::FORBIDDEN, e.to_string()))?;
    if s.runtime.human.answer(&id, body.answer) {
        Ok(Json(json!({ "answered": true })))
    } else {
        Err(ApiError(StatusCode::NOT_FOUND, "aucune question en attente avec cet identifiant".into()))
    }
}

/// Webhook : `POST /api/hooks/{id du pipeline}`, le corps de la requête devient la consigne.
/// Il s'ouvre avec le jeton de webhook (`X-AgentForge-Token` ou `Authorization: Bearer`), pas avec la clé de l'API :
/// un service tiers peut ainsi lancer un pipeline précis sans pouvoir lire ni piloter le reste.
async fn hook(State(s): State<ServerState>, UrlPath(id): UrlPath<String>, headers: axum::http::HeaderMap, body: axum::body::Bytes) -> Result<Response, ApiError> {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let given = header("x-agentforge-token").or_else(|| header("authorization").and_then(|a| a.strip_prefix("Bearer "))).unwrap_or_default();
    let r = &s.runtime;
    match crate::triggers::fire_webhook(&r.db, &r.secrets, &r.orchestrator, &id, given, &body).await {
        Ok(task_id) => Ok((StatusCode::ACCEPTED, Json(json!({ "task_id": task_id }))).into_response()),
        Err((code, error)) => Err(ApiError(StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), error)),
    }
}

pub fn router(state: ServerState) -> Router {
    let protected = Router::new()
        .route("/api/pipelines", get(pipelines))
        .route("/api/pipelines/{id}/runs", post(run))
        .route("/api/tasks", get(tasks))
        .route("/api/tasks/{id}", get(task))
        .route("/api/tasks/{id}/steps", get(steps))
        .route("/api/tasks/{id}/cancel", post(cancel))
        .route("/api/tasks/{id}/resume", post(resume))
        .route("/api/approvals", get(approvals))
        .route("/api/approvals/{task_id}/{from_agent_id}", post(decide))
        .route("/api/questions/{id}", post(answer))
        .layer(middleware::from_fn_with_state(state.clone(), require_key));
    // L'application de bureau appelle l'espace d'équipe depuis une autre origine. Aucun cookie n'est utilisé : seul
    // un jeton passé explicitement ouvre ces routes, donc toute origine peut y être admise. Les autres routes, qui
    // peuvent être ouvertes sans clé sur la machine elle-même, restent fermées aux pages web d'autres sites.
    let cors = tower_http::cors::CorsLayer::new().allow_origin(tower_http::cors::Any).allow_methods(tower_http::cors::Any).allow_headers(tower_http::cors::Any);
    let app = Router::new().route("/api/health", get(health)).route("/api/hooks/{id}", post(hook)).merge(protected).merge(crate::team::routes().layer(cors));
    let app = match &state.ui_dir {
        Some(dir) => app.fallback_service(tower_http::services::ServeDir::new(dir).fallback(tower_http::services::ServeFile::new(dir.join("index.html")))),
        None => app,
    };
    app.with_state(state)
}

/// L'adresse d'écoute est-elle limitée à cette machine ?
pub fn is_loopback(host: &str) -> bool {
    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    async fn start(api_key: Option<&str>) -> (String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let runtime = Arc::new(Runtime::init(dir.path()).await.unwrap());
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = router(ServerState::new(runtime, api_key.map(str::to_owned)));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, dir)
    }

    #[tokio::test]
    async fn health_is_open_and_the_rest_requires_the_key() {
        let (base, _dir) = start(Some("secret")).await;
        let http = reqwest::Client::new();
        let health: Value = http.get(format!("{base}/api/health")).send().await.unwrap().json().await.unwrap();
        assert_eq!(health["status"], "ok");
        assert_eq!(http.get(format!("{base}/api/pipelines")).send().await.unwrap().status(), 401);
        assert_eq!(http.get(format!("{base}/api/pipelines")).header("x-api-key", "faux").send().await.unwrap().status(), 401);
        let ok = http.get(format!("{base}/api/pipelines")).bearer_auth("secret").send().await.unwrap();
        assert_eq!(ok.status(), 200);
        assert_eq!(ok.json::<Value>().await.unwrap(), json!([]));
        // Le webhook ne s'ouvre pas avec la clé de l'API : il a son propre jeton.
        assert_eq!(http.post(format!("{base}/api/hooks/p1")).bearer_auth("secret").body("x").send().await.unwrap().status(), 401);
    }

    #[tokio::test]
    async fn unknown_pipeline_task_and_approval_are_404() {
        let (base, _dir) = start(None).await;
        let http = reqwest::Client::new();
        let run = http.post(format!("{base}/api/pipelines/inconnu/runs")).json(&json!({ "input": "x" })).send().await.unwrap();
        assert_eq!(run.status(), 404);
        assert_eq!(http.get(format!("{base}/api/tasks/absente")).send().await.unwrap().status(), 404);
        assert_eq!(http.post(format!("{base}/api/questions/absente")).json(&json!({ "answer": "oui" })).send().await.unwrap().status(), 404);
        let pending: Value = http.get(format!("{base}/api/approvals")).send().await.unwrap().json().await.unwrap();
        assert_eq!(pending, json!({ "validations": [], "questions": [] }));
        assert!(is_loopback("127.0.0.1") && is_loopback("localhost") && !is_loopback("0.0.0.0"));
    }

    /// Bout en bout sans modèle : un pipeline fait d'un nœud « transformation », lancé par l'API et attendu.
    #[tokio::test]
    async fn a_pipeline_runs_through_the_api() {
        use forge_core::models::{Agent, AgentOptions, LlmProvider, NodeConfig, Pipeline};
        let dir = tempfile::tempdir().unwrap();
        let runtime = Arc::new(Runtime::init(dir.path()).await.unwrap());
        let now = chrono::Utc::now();
        let node = runtime
            .db
            .create_agent(&Agent { version: 1,
                id: String::new(), name: "Gabarit".into(), role: "nœud".into(), system_prompt: String::new(), provider: LlmProvider::Ollama,
                model: "aucun".into(), temperature: 0.0, max_iterations: 1, pos_x: 0.0, pos_y: 0.0, created_at: now, updated_at: now,
            })
            .await
            .unwrap();
        let options = AgentOptions { node: Some(NodeConfig::Transform { template: "Reçu : {{tache}}".into() }), ..AgentOptions::default() };
        runtime.db.set_agent_options(&node.id, &options).await.unwrap();
        let p = runtime
            .db
            .create_pipeline(&Pipeline { version: 1, id: String::new(), name: "Accusé".into(), description: String::new(), enabled: true, trigger: json!({}), created_at: now })
            .await
            .unwrap();
        runtime.db.add_pipeline_agent(&p.id, &node.id).await.unwrap();

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = router(ServerState::new(runtime, None));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::new();

        // Par son nom, en attendant la fin.
        let done: Value = http.post(format!("{base}/api/pipelines/accusé/runs")).json(&json!({ "input": "bonjour", "wait": true })).send().await.unwrap().json().await.unwrap();
        assert_eq!(done["status"], "succeeded", "{done}");
        assert!(done["output"].to_string().contains("Reçu : bonjour"), "{done}");
        let id = done["id"].as_str().unwrap();
        let steps: Value = http.get(format!("{base}/api/tasks/{id}/steps")).send().await.unwrap().json().await.unwrap();
        assert!(!steps.as_array().unwrap().is_empty());

        // Sans attendre : 202, puis la tâche apparaît dans la liste.
        let started = http.post(format!("{base}/api/pipelines/{}/runs", p.id)).json(&json!({ "input": "encore" })).send().await.unwrap();
        assert_eq!(started.status(), 202);
        let tasks: Value = http.get(format!("{base}/api/tasks?limit=10")).send().await.unwrap().json().await.unwrap();
        assert_eq!(tasks.as_array().unwrap().len(), 2);
    }
}
