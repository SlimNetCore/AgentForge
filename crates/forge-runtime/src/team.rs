//! Espace d'équipe : connexion par compte, appel des commandes de l'application par HTTP, événements en direct
//! par WebSocket, et service de l'interface au navigateur.
//!
//! - `POST /api/rpc/{commande}` : mêmes noms et mêmes arguments JSON que l'application de bureau.
//! - `GET /api/live` (WebSocket) : le premier message authentifie (`{"t":"auth","token":…}`), puis le serveur
//!   diffuse les événements du moteur (`{"t":"event","e":…}`). Une commande en flux se lance par
//!   `{"t":"stream","id","cmd","args"}` ; ses événements reviennent en `{"t":"chunk","id","e"}`, puis
//!   `{"t":"done","id","result"}` ou `{"t":"done","id","error"}`.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as UrlPath, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use forge_db::users::User;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use crate::auth;
use crate::commands::error::CommandError;
use crate::commands::{dispatch, Caller, Permission, Role, Sink};
use crate::server::{ApiError, ServerState};

/// Code de fermeture du WebSocket quand la session n'est pas (ou plus) valide.
pub const CLOSE_UNAUTHORIZED: u16 = 4401;
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
/// Fermeture pour une raison qui n'est pas un refus : le client réessaie au lieu de se déconnecter.
const CLOSE_RETRY: u16 = 1011;
/// Échecs admis en un quart d'heure : pour un compte depuis une même provenance, pour un compte, pour une provenance.
const MAX_PER_PAIR: usize = 5;
const MAX_PER_EMAIL: usize = 20;
const MAX_PER_ADDRESS: usize = 50;
/// Argon2 réserve une vingtaine de Mo par calcul : on en borne le nombre en parallèle.
static HASHING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
const SESSION_RECHECK: Duration = Duration::from_secs(60);
/// Un lien coupé sans fermeture (veille, Wi-Fi perdu) ne se voit pas : on interroge régulièrement le client, et
/// sans la moindre trame de sa part pendant `IDLE_LIMIT` il quitte la présence.
const PING_EVERY: Duration = if cfg!(test) { Duration::from_millis(150) } else { Duration::from_secs(20) };
const IDLE_LIMIT: Duration = if cfg!(test) { Duration::from_millis(700) } else { Duration::from_secs(60) };
/// Messages de présence admis par seconde et par connexion : pointeur et glissement, annonces.
const MAX_MOVES_PER_SEC: u32 = 40;
const MAX_ANNOUNCES_PER_SEC: u32 = 8;

/// Fenêtre d'une seconde : combien de messages une connexion peut encore envoyer.
struct Window {
    start: std::time::Instant,
    count: u32,
}

impl Window {
    fn new() -> Self {
        Self { start: std::time::Instant::now(), count: 0 }
    }

    fn allow(&mut self, now: std::time::Instant, max: u32) -> bool {
        if now.duration_since(self.start) >= Duration::from_secs(1) {
            *self = Self { start: now, count: 0 };
        }
        self.count += 1;
        self.count <= max
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

fn unauthorized() -> ApiError {
    ApiError(StatusCode::UNAUTHORIZED, "connexion requise".into())
}

impl From<CommandError> for ApiError {
    fn from(e: CommandError) -> Self {
        let status = match &e {
            CommandError::Invalid(_) | CommandError::Unknown(_) => StatusCode::BAD_REQUEST,
            CommandError::Forbidden(_) => StatusCode::FORBIDDEN,
            CommandError::Conflict(_) => StatusCode::CONFLICT,
            CommandError::Unavailable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            CommandError::Db(forge_db::DbError::NotFound { .. }) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self(status, e.to_string())
    }
}

fn caller_of(user: &User) -> Caller {
    Caller { user_id: Some(user.id.clone()), name: user.name.clone(), role: Role::parse(&user.role).unwrap_or(Role::Viewer), team: true, client: None }
}

/// L'appelant d'un jeton : une session de compte, ou la clé d'API du serveur (rôle opérateur).
pub(crate) async fn authenticate(s: &ServerState, token: &str) -> Result<Caller, ApiError> {
    let token = token.trim();
    if token.is_empty() {
        return Err(unauthorized());
    }
    if s.api_key.as_deref().is_some_and(|k| auth::same(k, token)) {
        return Ok(Caller { user_id: None, name: "API".into(), role: Role::Operator, team: true, client: None });
    }
    match s.runtime.db.session_user(&auth::token_hash(token)).await? {
        Some(user) => Ok(caller_of(&user)),
        None => Err(unauthorized()),
    }
}

pub(crate) fn bearer(headers: &HeaderMap) -> &str {
    let value = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim);
    value("authorization").and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer "))).or_else(|| value("x-api-key")).unwrap_or_default()
}

async fn info(State(s): State<ServerState>) -> ApiResult<Value> {
    let users = s.runtime.db.user_count().await?;
    Ok(Json(json!({ "team": true, "needs_setup": users == 0, "version": env!("CARGO_PKG_VERSION") })))
}

fn user_json(u: &User) -> Value {
    json!({ "id": u.id, "email": u.email, "name": u.name, "role": u.role })
}

async fn open_session(s: &ServerState, user: &User) -> Result<Json<Value>, ApiError> {
    let (token, hash) = auth::new_token();
    s.runtime.db.session_create(&user.id, &hash, Utc::now() + chrono::Duration::days(auth::SESSION_DAYS)).await?;
    Ok(Json(json!({ "token": token, "user": user_json(user) })))
}

#[derive(Deserialize)]
struct Setup {
    token: String,
    email: String,
    name: String,
    password: String,
}

fn valid_identity(email: &str, name: &str) -> Result<(), ApiError> {
    let email = email.trim();
    if !email.contains('@') || email.len() < 3 || email.contains(char::is_whitespace) {
        return Err(ApiError(StatusCode::BAD_REQUEST, "adresse e-mail invalide".into()));
    }
    if name.trim().is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "le nom est obligatoire".into()));
    }
    Ok(())
}

/// Crée le premier compte (administrateur). Exige le jeton d'installation du serveur : un espace joignable
/// depuis Internet ne doit pas appartenir au premier venu.
async fn setup(State(s): State<ServerState>, Json(b): Json<Setup>) -> ApiResult<Value> {
    let Some(expected) = s.setup_token.as_deref() else {
        return Err(ApiError(StatusCode::FORBIDDEN, "création du premier compte fermée : démarrez le serveur avec AGENTFORGE_SETUP_TOKEN".into()));
    };
    if !s.limiter.check("setup") {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "trop de tentatives, réessayez dans un quart d'heure".into()));
    }
    if !auth::same(expected, b.token.trim()) {
        s.limiter.failed("setup");
        return Err(ApiError(StatusCode::FORBIDDEN, "jeton d'installation incorrect".into()));
    }
    // Vérifié après le jeton : sans lui, on n'apprend pas si l'espace est déjà installé.
    if s.runtime.db.user_count().await? > 0 {
        return Err(ApiError(StatusCode::CONFLICT, "l'espace a déjà un compte : connectez-vous".into()));
    }
    valid_identity(&b.email, &b.name)?;
    auth::check_password(&b.password).map_err(|m| ApiError(StatusCode::BAD_REQUEST, m))?;
    let hash = hash_blocking(b.password).await?;
    let user = s.runtime.db.user_create(&b.email, &b.name, Role::Admin.as_str(), &hash).await?;
    if s.lock_host_commands {
        forge_core::policy::set_host_commands(false);
    }
    // Le serveur n'appelle jamais lui-même le CLI d'un abonnement : seul le relais le fait, depuis l'application du membre.
    forge_core::policy::set_personal_providers(false);
    open_session(&s, &user).await
}

/// Argon2 coûte volontairement du temps : hors du fil des requêtes.
pub(crate) async fn hash_blocking(password: String) -> Result<String, ApiError> {
    let internal = |m: String| ApiError(StatusCode::INTERNAL_SERVER_ERROR, m);
    let _slot = HASHING.acquire().await.map_err(|e| internal(e.to_string()))?;
    tokio::task::spawn_blocking(move || auth::hash_password(&password)).await.map_err(|e| internal(e.to_string()))?.map_err(|e| internal(e.to_string()))
}

#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
}

/// Provenance d'une requête. L'en-tête X-Forwarded-For n'est cru que si la connexion vient d'un proxy (machine
/// elle-même ou réseau privé, comme le Caddy fourni) : un client direct ne choisit pas sa propre adresse.
fn client_address(parts: &Parts) -> String {
    let peer = parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip());
    let behind_proxy = peer.is_none_or(|ip| match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback() || v4.is_private()),
    });
    let forwarded = parts.headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.split(',').next()).map(|ip| ip.trim().to_owned()).filter(|ip| !ip.is_empty());
    match (behind_proxy, forwarded, peer) {
        (true, Some(ip), _) => ip,
        (_, _, Some(ip)) => ip.to_string(),
        _ => "inconnue".into(),
    }
}

async fn login(State(s): State<ServerState>, parts: Parts, Json(b): Json<Login>) -> ApiResult<Value> {
    let email = b.email.trim().to_lowercase();
    let address = client_address(&parts);
    // Cinq essais par compte depuis une même provenance ; des plafonds plus larges par compte et par provenance,
    // pour qu'un tiers ne puisse pas fermer la porte à un membre en se trompant à sa place.
    let (pair_key, email_key, address_key) = (format!("paire:{email}|{address}"), format!("email:{email}"), format!("ip:{address}"));
    if !s.limiter.admit(&[(&pair_key, MAX_PER_PAIR), (&email_key, MAX_PER_EMAIL), (&address_key, MAX_PER_ADDRESS)]) {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "trop de tentatives, réessayez dans un quart d'heure".into()));
    }
    let _slot = HASHING.acquire().await.map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let found = s.runtime.db.user_by_email(&b.email).await?;
    // Même sans compte, on vérifie une empreinte : le temps de réponse ne dit pas si l'adresse existe.
    let hash = found.as_ref().map_or_else(dummy_hash, |(_, h)| h.clone());
    let password = b.password;
    let ok = tokio::task::spawn_blocking(move || auth::verify_password(&password, &hash)).await.unwrap_or(false);
    match found {
        Some((user, _)) if ok && !user.disabled => {
            [&pair_key, &email_key].iter().for_each(|k| s.limiter.succeeded(k));
            let opened = open_session(&s, &user).await;
            if opened.is_ok() {
                crate::commands::activity::record(&s.runtime, forge_db::activity::NewActivity { actor_id: Some(user.id.clone()), actor_name: user.name.clone(), kind: "login".into(), subject_type: "member".into(), subject_id: None, subject_name: String::new(), pipeline_id: None }).await;
            }
            opened
        }
        _ => Err(ApiError(StatusCode::UNAUTHORIZED, "adresse ou mot de passe incorrect".into())),
    }
}

/// Réponse unique pour une invitation inconnue, expirée, révoquée ou déjà utilisée : rien à apprendre sur son état.
fn invitation_invalid() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "invitation invalide ou expirée".into())
}

/// Même plafond par adresse que la connexion : un lien se devine mal (244 bits), mais on ne laisse personne essayer.
fn admit_address(s: &ServerState, parts: &Parts) -> Result<(), ApiError> {
    let key = format!("ip:{}", client_address(parts));
    if s.limiter.admit(&[(&key, MAX_PER_ADDRESS)]) {
        Ok(())
    } else {
        Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "trop de tentatives, réessayez dans un quart d'heure".into()))
    }
}

/// Le jeton voyage dans le corps de la requête, jamais dans l'adresse : un proxy ne le journalise pas.
#[derive(Deserialize)]
struct InvitationToken {
    token: String,
}

/// Ce que la page d'arrivée a besoin de savoir d'un lien : valable ou non, et le rôle proposé.
async fn invitation_info(State(s): State<ServerState>, parts: Parts, Json(b): Json<InvitationToken>) -> ApiResult<Value> {
    admit_address(&s, &parts)?;
    Ok(Json(match s.runtime.db.invitation_get_valid(&auth::token_hash(b.token.trim())).await? {
        Some(i) => json!({ "valid": true, "role": i.role }),
        None => json!({ "valid": false }),
    }))
}

#[derive(Deserialize)]
struct Join {
    token: String,
    name: String,
    email: String,
    password: String,
}

/// Crée le compte d'un membre invité, au rôle fixé par l'invitation, et ouvre sa session. L'invitation n'est
/// consommée que si le compte est créé : une adresse déjà prise la laisse valable.
async fn join(State(s): State<ServerState>, parts: Parts, Json(b): Json<Join>) -> ApiResult<Value> {
    admit_address(&s, &parts)?;
    let hash = auth::token_hash(b.token.trim());
    if s.runtime.db.invitation_get_valid(&hash).await?.is_none() {
        return Err(invitation_invalid());
    }
    valid_identity(&b.email, &b.name)?;
    auth::check_password(&b.password).map_err(|m| ApiError(StatusCode::BAD_REQUEST, m))?;
    // Vérifié après le lien : sans invitation valable, on n'apprend pas quelles adresses ont un compte.
    if s.runtime.db.user_by_email(&b.email).await?.is_some() {
        return Err(ApiError(StatusCode::CONFLICT, "un compte existe déjà pour cette adresse : connectez-vous".into()));
    }
    let password_hash = hash_blocking(b.password).await?;
    let user = match s.runtime.db.invitation_redeem(&hash, &b.email, &b.name, &password_hash).await {
        Ok(user) => user,
        Err(forge_db::DbError::NotFound { .. }) => return Err(invitation_invalid()),
        Err(e) => return Err(e.into()),
    };
    let opened = open_session(&s, &user).await;
    if opened.is_ok() {
        crate::commands::activity::record(&s.runtime, forge_db::activity::NewActivity { actor_id: Some(user.id.clone()), actor_name: user.name.clone(), kind: "join".into(), subject_type: "member".into(), subject_id: None, subject_name: String::new(), pipeline_id: None }).await;
    }
    opened
}

/// Empreinte d'un mot de passe que personne ne connaît, pour les adresses sans compte.
fn dummy_hash() -> String {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| auth::hash_password(&uuid::Uuid::new_v4().to_string()).unwrap_or_default()).clone()
}

async fn logout(State(s): State<ServerState>, headers: HeaderMap) -> ApiResult<Value> {
    s.runtime.db.session_delete(&auth::token_hash(bearer(&headers))).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn me(State(s): State<ServerState>, headers: HeaderMap) -> ApiResult<Value> {
    let caller = authenticate(&s, bearer(&headers)).await?;
    Ok(Json(json!({ "id": caller.user_id, "name": caller.name, "role": caller.role.as_str() })))
}

async fn rpc(State(s): State<ServerState>, UrlPath(cmd): UrlPath<String>, headers: HeaderMap, body: axum::body::Bytes) -> ApiResult<Value> {
    let caller = authenticate(&s, bearer(&headers)).await?;
    let args = if body.iter().all(u8::is_ascii_whitespace) { Value::Null } else { serde_json::from_slice(&body).map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("corps JSON invalide : {e}")))? };
    // La page s'identifie pour reconnaître, dans les annonces de modification, celles qui viennent d'elle.
    let client = headers.get("x-client-id").and_then(|v| v.to_str().ok()).map(|v| v.chars().take(64).collect::<String>()).filter(|v| !v.is_empty());
    let caller = Caller { client, ..caller };
    Ok(Json(dispatch(&s.runtime, &caller, &cmd, args, None).await?))
}

async fn live(State(s): State<ServerState>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| live_loop(socket, s))
}

fn text(v: &Value) -> Message {
    Message::Text(v.to_string().into())
}

async fn close(mut socket: WebSocket, code: u16) {
    let _ = socket.send(Message::Close(Some(CloseFrame { code, reason: "".into() }))).await;
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ClientMessage {
    Auth { token: String },
    Stream { id: String, cmd: String, #[serde(default)] args: Value },
    /// Vue affichée, pipeline ouvert, élément sélectionné.
    Presence { #[serde(default)] view: String, #[serde(default)] pipeline: Option<String>, #[serde(default)] selected: Option<String> },
    /// Pointeur sur le canevas.
    Cursor { x: f64, y: f64 },
    /// Agent en cours de glissement.
    Drag { agent: String, x: f64, y: f64 },
    /// L'application de bureau offre l'abonnement Claude de son membre (CLI installé et connecté).
    RelayReady,
    /// Réponse à une requête `llm_request` relayée.
    LlmReply { id: String, #[serde(default)] response: Option<forge_core::llm::ChatResponse>, #[serde(default)] usage: Option<forge_core::llm::Usage>, #[serde(default)] error: Option<String> },
}

/// Retire l'offre de relais d'une connexion quand elle se termine, quelle qu'en soit la raison.
struct RelayOffer(Arc<crate::relay::RelayHub>, u64);

impl Drop for RelayOffer {
    fn drop(&mut self) {
        self.0.unregister(self.1);
    }
}

/// Retire la personne de la présence quand sa connexion se termine, quelle qu'en soit la raison.
struct Present(Arc<crate::presence::PresenceHub>, u64);

impl Drop for Present {
    fn drop(&mut self) {
        self.0.leave(self.1);
    }
}

/// Code de fermeture pour un échec d'authentification : seul un vrai refus déconnecte le client ; une panne
/// passagère (base occupée…) le laisse réessayer avec la même session.
fn close_code(e: &ApiError) -> u16 {
    if e.0 == StatusCode::UNAUTHORIZED { CLOSE_UNAUTHORIZED } else { CLOSE_RETRY }
}

async fn live_loop(mut socket: WebSocket, s: ServerState) {
    // 1. Authentification : le navigateur ne peut pas poser d'en-tête sur un WebSocket, et un jeton n'a pas sa place dans une URL.
    let first = tokio::time::timeout(AUTH_TIMEOUT, socket.recv()).await;
    let token = match first {
        Ok(Some(Ok(Message::Text(t)))) => match serde_json::from_str::<ClientMessage>(&t) {
            Ok(ClientMessage::Auth { token }) => token,
            _ => return close(socket, CLOSE_RETRY).await,
        },
        // Premier message jamais arrivé (réseau lent) : ce n'est pas un refus.
        _ => return close(socket, CLOSE_RETRY).await,
    };
    let mut caller = match authenticate(&s, &token).await {
        Ok(c) => c,
        Err(e) => return close(socket, close_code(&e)).await,
    };
    // Abonné avant de confirmer : aucun événement n'est perdu entre « prêt » et le rattrapage du client.
    let mut bus = s.runtime.bus.subscribe();
    if socket.send(text(&json!({ "t": "ready", "user": { "id": caller.user_id, "name": caller.name, "role": caller.role.as_str() } }))).await.is_err() {
        return;
    }
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Value>();
    // Présence : abonné avant de s'annoncer, pour recevoir sa propre arrivée dans la liste.
    let mut signals = s.presence.subscribe();
    let me = Present(s.presence.clone(), s.presence.join(caller.user_id.clone(), caller.name.clone()));
    let mut my_pipeline: Option<String> = None;
    let mut relay: Option<RelayOffer> = None;
    let mut can_edit = caller.allows(Permission::Edit);
    let with_me = |mut peers: Value| {
        peers["you"] = json!(me.1);
        peers
    };
    // Ce que ce membre a le droit de voir : un pipeline réservé à d'autres ne lui envoie aucun événement.
    let mut viewer = crate::commands::access::Viewer::new(&caller);
    let mut recheck = tokio::time::interval(SESSION_RECHECK);
    recheck.tick().await;
    let mut beat = tokio::time::interval(PING_EVERY);
    beat.tick().await;
    let mut last_heard = std::time::Instant::now();
    let (mut moves, mut announces) = (Window::new(), Window::new());
    loop {
        tokio::select! {
            event = bus.recv() => match event {
                Ok(e) => {
                    if !viewer.sees(&s.runtime, &e).await { continue }
                    let Ok(e) = serde_json::to_value(&e) else { continue };
                    if socket.send(text(&json!({ "t": "event", "e": e }))).await.is_err() { break }
                }
                // Client trop lent : il doit relire l'état, des événements lui ont échappé.
                Err(RecvError::Lagged(_)) => {
                    if socket.send(text(&json!({ "t": "resync" }))).await.is_err() { break }
                }
                Err(RecvError::Closed) => break,
            },
            Some(v) = out_rx.recv() => {
                if socket.send(text(&v)).await.is_err() { break }
            }
            signal = signals.recv() => match signal {
                Ok(sig) => {
                    let elsewhere = sig.pipeline.is_some() && sig.pipeline != my_pipeline;
                    if sig.from == me.1 || elsewhere { continue }
                    let mut message = if sig.message["t"] == "peers" { with_me(sig.message) } else { sig.message };
                    // La présence ne dit pas où se trouve quelqu'un dans un pipeline que ce membre ne voit pas.
                    if message["t"] == "peers" {
                        let hidden = crate::commands::access::hidden(&s.runtime, &caller).await.unwrap_or_default();
                        if !hidden.is_empty() && let Some(peers) = message["peers"].as_array_mut() {
                            for p in peers {
                                if p["pipeline"].as_str().is_some_and(|id| hidden.contains(id)) {
                                    p["pipeline"] = Value::Null;
                                    p["selected"] = Value::Null;
                                }
                            }
                        }
                    }
                    if socket.send(text(&message)).await.is_err() { break }
                }
                // Des annonces ont échappé à ce client : il reçoit la liste à jour.
                Err(RecvError::Lagged(_)) => {
                    if socket.send(text(&with_me(s.presence.peers()))).await.is_err() { break }
                }
                Err(RecvError::Closed) => break,
            },
            _ = beat.tick() => {
                if last_heard.elapsed() > IDLE_LIMIT { break }
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() { break }
            }
            _ = recheck.tick() => {
                match authenticate(&s, &token).await {
                    Ok(c) => {
                        can_edit = c.allows(Permission::Edit);
                        viewer.update(&c);
                        caller = c;
                    }
                    Err(e) => return close(socket, close_code(&e)).await,
                }
            }
            incoming = socket.recv() => {
                last_heard = std::time::Instant::now();
                match incoming {
                Some(Ok(Message::Text(t))) => {
                    let message = serde_json::from_str::<ClientMessage>(&t);
                    match &message {
                        // Au-delà du débit admis, le message est ignoré : la connexion reste ouverte.
                        Ok(ClientMessage::Presence { .. }) if !announces.allow(last_heard, MAX_ANNOUNCES_PER_SEC) => {}
                        Ok(ClientMessage::Cursor { .. } | ClientMessage::Drag { .. }) if !moves.allow(last_heard, MAX_MOVES_PER_SEC) => {}
                        Ok(ClientMessage::Presence { view, pipeline, selected }) => {
                            // S'annoncer sur un pipeline qu'on ne voit pas ne donne ni curseurs ni glissements.
                            let hidden = crate::commands::access::hidden(&s.runtime, &caller).await.unwrap_or_default();
                            let (pipeline, selected) = if pipeline.as_ref().is_some_and(|p| hidden.contains(p)) { (&None, &None) } else { (pipeline, selected) };
                            my_pipeline.clone_from(pipeline);
                            s.presence.update(me.1, view.clone(), pipeline.clone(), selected.clone());
                        }
                        Ok(ClientMessage::Cursor { x, y }) => s.presence.cursor(me.1, *x, *y),
                        // L'offre ne vaut que pour son propre compte (jamais pour une clé d'API) et avec le droit de lancer.
                        Ok(ClientMessage::RelayReady) if relay.is_none() && caller.allows(Permission::Run) => {
                            if let Some(user) = &caller.user_id {
                                relay = Some(RelayOffer(s.runtime.relay.clone(), s.runtime.relay.register(user, out_tx.clone())));
                            }
                        }
                        Ok(ClientMessage::LlmReply { id, response, usage, error }) => {
                            if let Some(offer) = &relay {
                                let result = match (response, error) {
                                    (Some(r), _) => Ok((r.clone(), usage.unwrap_or_default())),
                                    (None, e) => Err(e.clone().unwrap_or_else(|| "réponse vide".into())),
                                };
                                s.runtime.relay.reply(offer.1, id, result);
                            }
                        }
                        // Déplacer un agent demande le droit de modifier.
                        Ok(ClientMessage::Drag { agent, x, y }) if can_edit => s.presence.drag(me.1, agent.clone(), *x, *y),
                        _ => {}
                    }
                    if let Ok(ClientMessage::Stream { id, cmd, args }) = message {
                        // Le rôle a pu changer depuis l'ouverture : on relit la session à chaque commande.
                        let caller = match authenticate(&s, &token).await {
                            Ok(c) => c,
                            Err(e) => return close(socket, close_code(&e)).await,
                        };
                        let (rt, tx) = (s.runtime.clone(), out_tx.clone());
                        tokio::spawn(async move {
                            let (chunks, chunk_id) = (tx.clone(), id.clone());
                            let sink: Sink = Arc::new(move |e| chunks.send(json!({ "t": "chunk", "id": chunk_id, "e": e })).is_ok());
                            let done = match dispatch(&rt, &caller, &cmd, args, Some(sink)).await {
                                Ok(result) => json!({ "t": "done", "id": id, "result": result }),
                                Err(e) => json!({ "t": "done", "id": id, "error": e.to_string() }),
                            };
                            let _ = tx.send(done);
                        });
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
                }
            }
        }
    }
}

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route("/api/team/info", get(info))
        .route("/api/team/setup", post(setup))
        .route("/api/team/login", post(login))
        .route("/api/team/logout", post(logout))
        .route("/api/team/invitation", post(invitation_info))
        .route("/api/team/join", post(join))
        .route("/api/team/me", get(me))
        .route("/api/rpc/{cmd}", post(rpc))
        .route("/api/live", get(live))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::server::router;
    use crate::Runtime;

    async fn start(api_key: Option<&str>) -> (String, Arc<Runtime>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let runtime = Arc::new(Runtime::init(dir.path()).await.unwrap());
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = ServerState { setup_token: Some("jeton-installation".into()), ..ServerState::new(runtime.clone(), api_key.map(str::to_owned)) };
        tokio::spawn(async move { axum::serve(listener, router(state).into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap() });
        (base, runtime, dir)
    }

    fn owner(token: &str) -> Value {
        json!({ "token": token, "email": "sara@exemple.dz", "name": "Sara", "password": "mot de passe long" })
    }

    #[tokio::test]
    async fn the_first_account_needs_the_setup_token_and_is_created_once() {
        let (base, _rt, _dir) = start(None).await;
        let http = reqwest::Client::new();
        let info: Value = http.get(format!("{base}/api/team/info")).send().await.unwrap().json().await.unwrap();
        assert_eq!((info["team"].as_bool(), info["needs_setup"].as_bool()), (Some(true), Some(true)));
        assert_eq!(http.post(format!("{base}/api/team/setup")).json(&owner("faux")).send().await.unwrap().status(), 403);
        let short = json!({ "token": "jeton-installation", "email": "sara@exemple.dz", "name": "Sara", "password": "court" });
        assert_eq!(http.post(format!("{base}/api/team/setup")).json(&short).send().await.unwrap().status(), 400);
        let created = http.post(format!("{base}/api/team/setup")).json(&owner("jeton-installation")).send().await.unwrap();
        assert_eq!(created.status(), 200);
        let created: Value = created.json().await.unwrap();
        assert_eq!(created["user"]["role"], "admin");
        assert!(created["token"].as_str().is_some_and(|t| t.len() == 64));
        assert_eq!(http.post(format!("{base}/api/team/setup")).json(&owner("jeton-installation")).send().await.unwrap().status(), 409);
        let info: Value = http.get(format!("{base}/api/team/info")).send().await.unwrap().json().await.unwrap();
        assert_eq!(info["needs_setup"], false);
    }

    #[tokio::test]
    async fn commands_need_a_session_and_follow_the_role() {
        let (base, rt, _dir) = start(Some("cle-api")).await;
        let http = reqwest::Client::new();
        let rpc = |cmd: &str| http.post(format!("{base}/api/rpc/{cmd}"));
        assert_eq!(rpc("agent_list").send().await.unwrap().status(), 401);
        assert_eq!(rpc("agent_list").bearer_auth("jeton-invente").send().await.unwrap().status(), 401);

        let created: Value = http.post(format!("{base}/api/team/setup")).json(&owner("jeton-installation")).send().await.unwrap().json().await.unwrap();
        let admin = created["token"].as_str().unwrap().to_owned();
        let list = rpc("agent_list").bearer_auth(&admin).send().await.unwrap();
        assert_eq!(list.status(), 200);
        assert_eq!(list.json::<Value>().await.unwrap(), json!([]));
        // Sans corps, avec des arguments mal formés, avec une commande inconnue.
        assert_eq!(rpc("agent_get").bearer_auth(&admin).send().await.unwrap().status(), 400);
        assert_eq!(rpc("task_list").bearer_auth(&admin).json(&json!({ "limit": "dix" })).send().await.unwrap().status(), 400);
        assert_eq!(rpc("agent_get").bearer_auth(&admin).body("{pas du json").send().await.unwrap().status(), 400);
        assert_eq!(rpc("commande_inconnue").bearer_auth(&admin).send().await.unwrap().status(), 400);
        assert_eq!(rpc("agent_get").bearer_auth(&admin).json(&json!({ "id": "absent" })).send().await.unwrap().status(), 404);

        // Un lecteur lit mais ne modifie pas ; la clé d'API agit comme un opérateur.
        let hash = auth::hash_password("mot de passe long").unwrap();
        rt.db.user_create("lecteur@exemple.dz", "Lecteur", "viewer", &hash).await.unwrap();
        let viewer: Value = http.post(format!("{base}/api/team/login")).json(&json!({ "email": "LECTEUR@exemple.dz", "password": "mot de passe long" })).send().await.unwrap().json().await.unwrap();
        let viewer = viewer["token"].as_str().unwrap().to_owned();
        assert_eq!(rpc("agent_list").bearer_auth(&viewer).send().await.unwrap().status(), 200);
        assert_eq!(rpc("agent_delete").bearer_auth(&viewer).json(&json!({ "id": "x" })).send().await.unwrap().status(), 403);
        assert_eq!(rpc("agent_list").bearer_auth("cle-api").send().await.unwrap().status(), 200);
        assert_eq!(rpc("agent_delete").bearer_auth("cle-api").json(&json!({ "id": "x" })).send().await.unwrap().status(), 403);

        // Déconnexion : le jeton ne vaut plus rien.
        let me: Value = http.get(format!("{base}/api/team/me")).bearer_auth(&viewer).send().await.unwrap().json().await.unwrap();
        assert_eq!((me["name"].as_str(), me["role"].as_str()), (Some("Lecteur"), Some("viewer")));
        assert_eq!(http.post(format!("{base}/api/team/logout")).bearer_auth(&viewer).send().await.unwrap().status(), 200);
        assert_eq!(rpc("agent_list").bearer_auth(&viewer).send().await.unwrap().status(), 401);
    }

    #[tokio::test]
    async fn wrong_passwords_are_refused_then_rate_limited() {
        let (base, rt, _dir) = start(None).await;
        let http = reqwest::Client::new();
        let hash = auth::hash_password("mot de passe long").unwrap();
        let user = rt.db.user_create("amine@exemple.dz", "Amine", "editor", &hash).await.unwrap();
        let login = |email: &str, pw: &str| http.post(format!("{base}/api/team/login")).json(&json!({ "email": email, "password": pw })).send();
        assert_eq!(login("inconnu@exemple.dz", "mot de passe long").await.unwrap().status(), 401);
        // Un compte désactivé ne se connecte plus.
        rt.db.user_update(&user.id, "Amine", "editor", true).await.unwrap();
        assert_eq!(login("amine@exemple.dz", "mot de passe long").await.unwrap().status(), 401);
        rt.db.user_update(&user.id, "Amine", "editor", false).await.unwrap();
        for _ in 0..4 {
            assert_eq!(login("amine@exemple.dz", "faux").await.unwrap().status(), 401);
        }
        // Cinq échecs (dont celui du compte désactivé) : même le bon mot de passe attend.
        assert_eq!(login("amine@exemple.dz", "mot de passe long").await.unwrap().status(), 429);
    }

    #[tokio::test]
    async fn the_older_api_routes_follow_accounts_once_the_space_has_some() {
        let (base, rt, _dir) = start(None).await;
        let http = reqwest::Client::new();
        // Serveur sans compte ni clé, sur la machine elle-même : comportement d'avant.
        assert_eq!(http.get(format!("{base}/api/pipelines")).send().await.unwrap().status(), 200);
        let hash = auth::hash_password("mot de passe long").unwrap();
        rt.db.user_create("lecteur@exemple.dz", "Lecteur", "viewer", &hash).await.unwrap();
        assert_eq!(http.get(format!("{base}/api/pipelines")).send().await.unwrap().status(), 401);
        let opened: Value = http.post(format!("{base}/api/team/login")).json(&json!({ "email": "lecteur@exemple.dz", "password": "mot de passe long" })).send().await.unwrap().json().await.unwrap();
        let viewer = opened["token"].as_str().unwrap();
        assert_eq!(http.get(format!("{base}/api/pipelines")).bearer_auth(viewer).send().await.unwrap().status(), 200);
        assert_eq!(http.post(format!("{base}/api/pipelines/x/runs")).bearer_auth(viewer).json(&json!({})).send().await.unwrap().status(), 403);
    }

    #[test]
    fn only_a_real_refusal_signs_the_client_out() {
        assert_eq!(close_code(&unauthorized()), CLOSE_UNAUTHORIZED);
        assert_eq!(close_code(&ApiError(StatusCode::INTERNAL_SERVER_ERROR, "base occupée".into())), CLOSE_RETRY);
    }

    #[tokio::test]
    async fn other_origins_only_reach_the_routes_that_need_a_token() {
        let (base, _rt, _dir) = start(None).await;
        let http = reqwest::Client::new();
        let allowed = |path: &str| {
            let req = http.get(format!("{base}{path}")).header("origin", "https://ailleurs.example").send();
            async move { req.await.unwrap().headers().contains_key("access-control-allow-origin") }
        };
        assert!(allowed("/api/team/info").await);
        // Sans clé d'API, ces routes sont ouvertes sur la machine : une page web ouverte dans le navigateur ne doit pas les lire.
        assert!(!allowed("/api/pipelines").await);
    }

    #[tokio::test]
    async fn failed_logins_from_one_address_do_not_lock_the_member_out_everywhere() {
        let (base, rt, _dir) = start(None).await;
        let http = reqwest::Client::new();
        let hash = auth::hash_password("mot de passe long").unwrap();
        rt.db.user_create("sara@exemple.dz", "Sara", "admin", &hash).await.unwrap();
        let login = |ip: &str, pw: &str| http.post(format!("{base}/api/team/login")).header("x-forwarded-for", ip).json(&json!({ "email": "sara@exemple.dz", "password": pw })).send();
        for _ in 0..5 {
            assert_eq!(login("203.0.113.9", "faux").await.unwrap().status(), 401);
        }
        assert_eq!(login("203.0.113.9", "mot de passe long").await.unwrap().status(), 429);
        assert_eq!(login("198.51.100.7", "mot de passe long").await.unwrap().status(), 200);
    }

    type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    async fn open(base: &str, token: &str) -> Ws {
        use futures_util::SinkExt;
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("{}/api/live", base.replace("http://", "ws://"))).await.unwrap();
        ws.send(tokio_tungstenite::tungstenite::Message::text(json!({ "t": "auth", "token": token }).to_string())).await.unwrap();
        ws
    }

    async fn say(ws: &mut Ws, message: Value) {
        use futures_util::SinkExt;
        ws.send(tokio_tungstenite::tungstenite::Message::text(message.to_string())).await.unwrap();
    }

    /// Prochain message dont le type est dans `kinds` et qui satisfait `wanted` (cinq secondes au plus).
    async fn next_where(ws: &mut Ws, kinds: &[&str], wanted: impl Fn(&Value) -> bool) -> Value {
        use futures_util::StreamExt;
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let msg = ws.next().await.expect("connexion fermée").unwrap();
                let Ok(text) = msg.to_text() else { continue };
                let Ok(v) = serde_json::from_str::<Value>(text) else { continue };
                if kinds.contains(&v["t"].as_str().unwrap_or_default()) && wanted(&v) {
                    return v;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("aucun message {kinds:?} attendu n'est arrivé"))
    }

    async fn member_token(base: &str, rt: &Runtime, email: &str, name: &str, role: &str) -> String {
        let hash = auth::hash_password("mot de passe long").unwrap();
        rt.db.user_create(email, name, role, &hash).await.unwrap();
        let opened: Value = reqwest::Client::new().post(format!("{base}/api/team/login")).json(&json!({ "email": email, "password": "mot de passe long" })).send().await.unwrap().json().await.unwrap();
        opened["token"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn two_members_see_each_other_and_a_closed_tab_disappears() {
        let (base, rt, _dir) = start(None).await;
        let sara = member_token(&base, &rt, "sara@exemple.dz", "Sara", "editor").await;
        let amine = member_token(&base, &rt, "amine@exemple.dz", "Amine", "viewer").await;
        let count = |n: usize| move |v: &Value| v["peers"].as_array().is_some_and(|p| p.len() == n);
        let mut a = open(&base, &sara).await;
        let alone = next_where(&mut a, &["peers"], count(1)).await;
        assert_eq!(alone["peers"][0]["name"], "Sara");
        assert_eq!(alone["you"], alone["peers"][0]["conn"]);
        let mut b = open(&base, &amine).await;
        next_where(&mut a, &["peers"], count(2)).await;
        next_where(&mut b, &["peers"], count(2)).await;
        // Ce qu'Amine a ouvert arrive chez Sara.
        say(&mut b, json!({ "t": "presence", "view": "studio", "pipeline": "p1", "selected": "agent:a1" })).await;
        let seen = next_where(&mut a, &["peers"], |v| v["peers"].as_array().is_some_and(|p| p.iter().any(|x| x["name"] == "Amine" && x["pipeline"] == "p1" && x["selected"] == "agent:a1"))).await;
        assert_eq!(seen["peers"].as_array().map(Vec::len), Some(2));
        say(&mut a, json!({ "t": "presence", "view": "studio", "pipeline": "p1", "selected": null })).await;
        next_where(&mut b, &["peers"], |v| v["peers"].as_array().is_some_and(|p| p.iter().any(|x| x["name"] == "Sara" && x["pipeline"] == "p1"))).await;
        // Un lecteur ne déplace rien : son glissement est ignoré, son pointeur passe.
        say(&mut b, json!({ "t": "drag", "agent": "a1", "x": 1, "y": 2 })).await;
        say(&mut b, json!({ "t": "cursor", "x": 5, "y": 6 })).await;
        let first = next_where(&mut a, &["drag", "cursor"], |_| true).await;
        assert_eq!((first["t"].as_str(), first["x"].as_f64(), first["y"].as_f64()), (Some("cursor"), Some(5.0), Some(6.0)));
        say(&mut a, json!({ "t": "drag", "agent": "a1", "x": 30, "y": 40 })).await;
        let drag = next_where(&mut b, &["drag", "cursor"], |_| true).await;
        assert_eq!((drag["t"].as_str(), drag["agent"].as_str(), drag["x"].as_f64()), (Some("drag"), Some("a1"), Some(30.0)));
        // Onglet fermé : la personne disparaît chez les autres.
        drop(a);
        let left = next_where(&mut b, &["peers"], count(1)).await;
        assert_eq!(left["peers"][0]["name"], "Amine");
    }

    /// Le serveur relaie un appel au modèle à l'application du membre qui a lancé l'exécution, et seulement à elle.
    #[tokio::test]
    async fn a_subscription_call_is_relayed_to_the_starters_app_only() {
        use forge_core::llm::{ChatMessage, ChatRequest};
        use forge_orchestrator::PersonalLlm;
        let (base, rt, _dir) = start(None).await;
        let sara = member_token(&base, &rt, "sara@exemple.dz", "Sara", "operator").await;
        let amine = member_token(&base, &rt, "amine@exemple.dz", "Amine", "operator").await;
        let sara_id = rt.db.user_by_email("sara@exemple.dz").await.unwrap().unwrap().0.id;
        let task = rt.db.create_task(&forge_core::models::Task { id: String::new(), pipeline_id: None, agent_id: None, title: "t".into(), external_ref: None, status: forge_core::models::TaskStatus::Pending, input: json!({}), output: None, error: None, created_at: chrono::Utc::now(), finished_at: None }).await.unwrap();
        rt.db.set_task_started_user(&task.id, &sara_id).await.unwrap();
        let mut a = open(&base, &sara).await;
        let mut b = open(&base, &amine).await;
        say(&mut a, json!({ "t": "relay_ready" })).await;
        say(&mut b, json!({ "t": "relay_ready" })).await;
        // Laisse au serveur le temps d'enregistrer les deux offres.
        let client = loop {
            match rt.relay.client(&task.id).await {
                Ok(c) => break c,
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        };
        let call = tokio::spawn(async move { client.chat(ChatRequest { model: "m".into(), temperature: 0.0, messages: vec![ChatMessage::user("salut")], tools: vec![] }).await });
        let asked = next_where(&mut a, &["llm_request"], |_| true).await;
        assert_eq!(asked["req"]["messages"][0]["content"], "salut");
        // Amine répond à la requête de Sara : sans effet. Celle de Sara aboutit.
        say(&mut b, json!({ "t": "llm_reply", "id": asked["id"], "response": { "content": "usurpée", "tool_calls": [] } })).await;
        say(&mut a, json!({ "t": "llm_reply", "id": asked["id"], "response": { "content": "bonjour de Sara", "tool_calls": [] } })).await;
        assert_eq!(call.await.unwrap().unwrap().content, "bonjour de Sara");
        assert_eq!(rt.relay.pending_count(), 0);
    }

    #[tokio::test]
    async fn a_member_whose_link_went_silent_leaves_the_presence() {
        let (base, rt, _dir) = start(None).await;
        let sara = member_token(&base, &rt, "sara@exemple.dz", "Sara", "editor").await;
        let amine = member_token(&base, &rt, "amine@exemple.dz", "Amine", "editor").await;
        let count = |n: usize| move |v: &Value| v["peers"].as_array().is_some_and(|p| p.len() == n);
        let mut a = open(&base, &sara).await;
        let mut b = open(&base, &amine).await;
        next_where(&mut b, &["peers"], count(2)).await;
        // Sara ne lit plus rien : elle ne répond donc pas aux interrogations du serveur, sans pour autant fermer.
        let _silent = &mut a;
        let left = next_where(&mut b, &["peers"], count(1)).await;
        assert_eq!(left["peers"][0]["name"], "Amine");
    }

    #[test]
    fn a_flood_of_pointer_messages_is_cut_at_the_limit() {
        let start = std::time::Instant::now();
        let mut w = Window { start, count: 0 };
        let allowed = (0..100).filter(|_| w.allow(start, 40)).count();
        assert_eq!(allowed, 40);
        // La seconde suivante repart à zéro.
        assert!(w.allow(start + Duration::from_millis(1100), 40));
    }

    #[tokio::test]
    async fn a_refused_token_closes_with_4401() {
        use futures_util::StreamExt;
        let (base, _rt, _dir) = start(None).await;
        let mut ws = open(&base, "jeton-inconnu").await;
        let closed = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.unwrap().unwrap().unwrap();
        match closed {
            tokio_tungstenite::tungstenite::Message::Close(Some(frame)) => assert_eq!(u16::from(frame.code), CLOSE_UNAUTHORIZED),
            other => panic!("fermeture attendue, reçu {other:?}"),
        }
    }

    /// Espace installé avec son administratrice ; renvoie son jeton de session.
    async fn installed(base: &str) -> String {
        let created: Value = reqwest::Client::new().post(format!("{base}/api/team/setup")).json(&owner("jeton-installation")).send().await.unwrap().json().await.unwrap();
        created["token"].as_str().unwrap().to_owned()
    }

    fn join_body(token: &str, email: &str) -> Value {
        json!({ "token": token, "name": "Amine", "email": email, "password": "mot de passe long" })
    }

    #[tokio::test]
    async fn an_invitation_creates_one_account_once() {
        let (base, rt, _dir) = start(None).await;
        let (http, admin) = (reqwest::Client::new(), installed(&base).await);
        let made: Value = http.post(format!("{base}/api/rpc/invitation_create")).bearer_auth(&admin).json(&json!({ "role": "operator", "hours": null })).send().await.unwrap().json().await.unwrap();
        let token = made["token"].as_str().unwrap().to_owned();
        assert!(token.len() >= 64, "au moins 32 octets, en hexadécimal");
        let seen: Value = http.post(format!("{base}/api/team/invitation")).json(&json!({ "token": token })).send().await.unwrap().json().await.unwrap();
        assert_eq!((seen["valid"].as_bool(), seen["role"].as_str()), (Some(true), Some("operator")));
        let joined = http.post(format!("{base}/api/team/join")).json(&join_body(&token, "amine@exemple.dz")).send().await.unwrap();
        assert_eq!(joined.status(), 200);
        let joined: Value = joined.json().await.unwrap();
        assert_eq!((joined["user"]["role"].as_str(), joined["user"]["name"].as_str()), (Some("operator"), Some("Amine")));
        let me = http.get(format!("{base}/api/team/me")).bearer_auth(joined["token"].as_str().unwrap()).send().await.unwrap();
        assert_eq!(me.status(), 200, "la session ouverte à l'arrivée fonctionne");
        assert_eq!(http.post(format!("{base}/api/team/join")).json(&join_body(&token, "autre@exemple.dz")).send().await.unwrap().status(), 404, "usage unique");
        assert_eq!(rt.db.user_count().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn an_admin_invitation_is_refused_and_only_admins_manage_invitations_and_groups() {
        let (base, rt, _dir) = start(None).await;
        let (http, admin) = (reqwest::Client::new(), installed(&base).await);
        let rpc = |cmd: &str| http.post(format!("{base}/api/rpc/{cmd}"));
        assert_eq!(rpc("invitation_create").bearer_auth(&admin).json(&json!({ "role": "admin", "hours": 24 })).send().await.unwrap().status(), 400);
        assert_eq!(rpc("invitation_create").bearer_auth(&admin).json(&json!({ "role": "reader", "hours": 24 })).send().await.unwrap().status(), 400);
        assert_eq!(rpc("invitation_create").bearer_auth(&admin).json(&json!({ "role": "viewer", "hours": 0 })).send().await.unwrap().status(), 400, "moins d'une heure");
        assert_eq!(rpc("invitation_create").bearer_auth(&admin).json(&json!({ "role": "viewer", "hours": 721 })).send().await.unwrap().status(), 400, "plus de trente jours");
        let hash = auth::hash_password("mot de passe long").unwrap();
        rt.db.user_create("editeur@exemple.dz", "Éditeur", "editor", &hash).await.unwrap();
        let editor: Value = http.post(format!("{base}/api/team/login")).json(&json!({ "email": "editeur@exemple.dz", "password": "mot de passe long" })).send().await.unwrap().json().await.unwrap();
        let editor = editor["token"].as_str().unwrap();
        for (cmd, args) in [("invitation_create", json!({ "role": "viewer", "hours": 24 })), ("invitation_list", json!({})), ("invitation_revoke", json!({ "id": "x" })), ("group_create", json!({ "name": "G" })), ("group_list", json!({})), ("group_delete", json!({ "id": "x" })), ("group_set_members", json!({ "id": "x", "userIds": [] }))] {
            assert_eq!(rpc(cmd).bearer_auth(editor).json(&args).send().await.unwrap().status(), 403, "{cmd}");
        }
    }

    #[tokio::test]
    async fn an_expired_or_revoked_invitation_looks_like_an_unknown_one() {
        let (base, rt, _dir) = start(None).await;
        let (http, admin) = (reqwest::Client::new(), installed(&base).await);
        rt.db.invitation_create("viewer", None, chrono::Utc::now() - chrono::Duration::hours(1), &auth::token_hash("perimee")).await.unwrap();
        let made: Value = http.post(format!("{base}/api/rpc/invitation_create")).bearer_auth(&admin).json(&json!({ "role": "viewer", "hours": 24 })).send().await.unwrap().json().await.unwrap();
        http.post(format!("{base}/api/rpc/invitation_revoke")).bearer_auth(&admin).json(&json!({ "id": made["id"] })).send().await.unwrap();
        let revoked = made["token"].as_str().unwrap();
        let mut answers = Vec::new();
        for token in ["perimee", revoked, "inconnue"] {
            let seen = http.post(format!("{base}/api/team/invitation")).json(&json!({ "token": token })).send().await.unwrap();
            let status = seen.status();
            let joined = http.post(format!("{base}/api/team/join")).json(&join_body(token, "x@exemple.dz")).send().await.unwrap();
            answers.push((status, seen.text().await.unwrap(), joined.status(), joined.text().await.unwrap()));
        }
        assert_eq!(answers[0], answers[1]);
        assert_eq!(answers[1], answers[2]);
        assert_eq!(answers[0].1, "{\"valid\":false}");
        assert_eq!(rt.db.user_count().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn a_taken_email_keeps_the_invitation_valid() {
        let (base, _rt, _dir) = start(None).await;
        let (http, admin) = (reqwest::Client::new(), installed(&base).await);
        let made: Value = http.post(format!("{base}/api/rpc/invitation_create")).bearer_auth(&admin).json(&json!({ "role": "viewer", "hours": 24 })).send().await.unwrap().json().await.unwrap();
        let token = made["token"].as_str().unwrap();
        assert_eq!(http.post(format!("{base}/api/team/join")).json(&join_body(token, "SARA@exemple.dz")).send().await.unwrap().status(), 409);
        assert_eq!(http.post(format!("{base}/api/team/join")).json(&json!({ "token": token, "name": "A", "email": "a@exemple.dz", "password": "court" })).send().await.unwrap().status(), 400, "mot de passe trop court");
        assert_eq!(http.post(format!("{base}/api/team/join")).json(&join_body(token, "amine@exemple.dz")).send().await.unwrap().status(), 200, "l'invitation n'avait pas été consommée");
    }

    #[tokio::test]
    async fn the_token_is_shown_once() {
        let (base, rt, _dir) = start(None).await;
        let (http, admin) = (reqwest::Client::new(), installed(&base).await);
        let made: Value = http.post(format!("{base}/api/rpc/invitation_create")).bearer_auth(&admin).json(&json!({ "role": "viewer", "hours": 24 })).send().await.unwrap().json().await.unwrap();
        let token = made["token"].as_str().unwrap();
        let listed = http.post(format!("{base}/api/rpc/invitation_list")).bearer_auth(&admin).send().await.unwrap().text().await.unwrap();
        assert!(listed.contains(made["id"].as_str().unwrap()));
        assert!(!listed.contains(token) && !listed.contains(&auth::token_hash(token)), "la liste ne rend ni le jeton ni son empreinte");
        let stored: String = sqlx::query_scalar("SELECT token_hash FROM invitations").fetch_one(rt.db.pool()).await.unwrap();
        assert_ne!(stored, token, "la base ne garde pas le jeton");
        assert_eq!(stored, auth::token_hash(token));
    }

    #[tokio::test]
    async fn join_is_rate_limited() {
        let (base, _rt, _dir) = start(None).await;
        let http = reqwest::Client::new();
        let mut statuses = Vec::new();
        for n in 0..70 {
            statuses.push(http.post(format!("{base}/api/team/join")).json(&join_body(&format!("jeton-{n}"), "x@exemple.dz")).send().await.unwrap().status().as_u16());
        }
        assert!(statuses.contains(&404) && statuses.contains(&429), "{statuses:?}");
        assert_eq!(http.post(format!("{base}/api/team/invitation")).json(&json!({ "token": "jeton-1" })).send().await.unwrap().status(), 429, "la consultation partage le plafond de l'adresse");
    }

    /// Un espace avec un pipeline « Secret » réservé à Sara, un pipeline « Ouvert », une exécution de chacun.
    /// Renvoie (jeton de l'administratrice, jeton de Sara, jeton de Bob, exécution secrète, exécution ouverte, pipeline secret).
    async fn restricted_world(base: &str, rt: &Runtime) -> (String, String, String, String, String, String) {
        use forge_core::models::{Task, TaskStatus};
        let http = reqwest::Client::new();
        let admin = installed(base).await;
        let sara = member_token(base, rt, "sara2@exemple.dz", "Sara2", "editor").await;
        let bob = member_token(base, rt, "bob@exemple.dz", "Bob", "editor").await;
        let make = |name: &'static str| {
            let (http, admin) = (&http, &admin);
            async move {
                let made: Value = http.post(format!("{base}/api/rpc/pipeline_create")).bearer_auth(admin).json(&json!({ "name": name, "description": "", "trigger": null })).send().await.unwrap().json().await.unwrap();
                made["id"].as_str().unwrap().to_owned()
            }
        };
        let (secret, open) = (make("Secret").await, make("Ouvert").await);
        let sara_id = rt.db.user_by_email("sara2@exemple.dz").await.unwrap().unwrap().0.id;
        let set = http.post(format!("{base}/api/rpc/pipeline_access_set")).bearer_auth(&admin).json(&json!({ "pipelineId": secret, "subjects": [{ "type": "user", "id": sara_id }] })).send().await.unwrap();
        assert_eq!(set.status(), 200);
        let task = |p: &str| {
            let t = Task { id: String::new(), pipeline_id: Some(p.into()), agent_id: None, title: "t".into(), external_ref: None, status: TaskStatus::Succeeded, input: json!({}), output: None, error: None, created_at: chrono::Utc::now(), finished_at: None };
            let db = rt.db.clone();
            async move { db.create_task(&t).await.unwrap().id }
        };
        let (secret_task, open_task) = (task(&secret).await, task(&open).await);
        (admin, sara, bob, secret_task, open_task, secret)
    }

    #[tokio::test]
    async fn the_ws_stream_skips_restricted_events() {
        use forge_core::models::TaskStatus;
        use forge_orchestrator::events::BusEvent;
        let (base, rt, _dir) = start(None).await;
        let (_admin, sara, bob, secret_task, open_task, _secret) = restricted_world(&base, &rt).await;
        let (mut s, mut b) = (open(&base, &sara).await, open(&base, &bob).await);
        next_where(&mut s, &["ready"], |_| true).await;
        next_where(&mut b, &["ready"], |_| true).await;
        // D'abord l'événement du pipeline réservé, puis celui du pipeline ouvert : Bob ne reçoit que le second.
        rt.bus.publish(BusEvent::TaskFinished { task_id: secret_task.clone(), status: TaskStatus::Succeeded });
        rt.bus.publish(BusEvent::TaskFinished { task_id: open_task.clone(), status: TaskStatus::Succeeded });
        let first_for_bob = next_where(&mut b, &["event"], |v| v["e"]["type"] == "task_finished").await;
        assert_eq!(first_for_bob["e"]["task_id"], open_task.as_str(), "Bob ne doit jamais voir l'événement du pipeline réservé");
        let first_for_sara = next_where(&mut s, &["event"], |v| v["e"]["type"] == "task_finished").await;
        assert_eq!(first_for_sara["e"]["task_id"], secret_task.as_str());
    }

    #[tokio::test]
    async fn rest_task_routes_follow_the_restriction() {
        let (base, rt, _dir) = start(None).await;
        let (admin, sara, bob, secret_task, open_task, secret) = restricted_world(&base, &rt).await;
        let http = reqwest::Client::new();
        let get = |path: String, token: String| {
            let http = http.clone();
            let url = format!("{base}{path}");
            async move { http.get(url).bearer_auth(token).send().await.unwrap() }
        };
        let ids = |v: Value| v.as_array().unwrap().iter().filter_map(|x| x["id"].as_str().map(str::to_owned)).collect::<Vec<_>>();
        let bobs = ids(get("/api/tasks".into(), bob.clone()).await.json().await.unwrap());
        assert!(bobs.contains(&open_task) && !bobs.contains(&secret_task), "{bobs:?}");
        for token in [&sara, &admin] {
            assert!(ids(get("/api/tasks".into(), token.clone()).await.json().await.unwrap()).contains(&secret_task));
        }
        assert_eq!(get(format!("/api/tasks/{secret_task}"), bob.clone()).await.status(), 404);
        assert_eq!(get(format!("/api/tasks/{secret_task}/steps"), bob.clone()).await.status(), 404);
        assert_eq!(get(format!("/api/tasks/{open_task}"), bob.clone()).await.status(), 200);
        assert_eq!(get(format!("/api/tasks/{secret_task}"), sara.clone()).await.status(), 200);
        let post = |path: String, token: String| {
            let http = http.clone();
            let url = format!("{base}{path}");
            async move { http.post(url).bearer_auth(token).json(&json!({ "input": "x", "approve": true })).send().await.unwrap() }
        };
        assert_eq!(post(format!("/api/tasks/{secret_task}/cancel"), bob.clone()).await.status(), 404);
        assert_eq!(post(format!("/api/tasks/{secret_task}/resume"), bob.clone()).await.status(), 404);
        assert_eq!(post(format!("/api/pipelines/{secret}/runs"), bob.clone()).await.status(), 404);
        let pipelines = get("/api/pipelines".into(), bob.clone()).await.json::<Value>().await.unwrap();
        assert!(ids(pipelines).iter().all(|p| *p != secret));
        assert_eq!(post(format!("/api/approvals/{secret_task}/a1"), bob.clone()).await.status(), 404);
    }
}
