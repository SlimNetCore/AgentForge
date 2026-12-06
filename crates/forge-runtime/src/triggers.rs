//! Déclencheurs automatiques des pipelines : planification, surveillance d'un dossier,
//! sondage Jira, messages Slack, e-mails et webhook.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, NaiveTime};
use forge_connectors::jira::JiraClient;
use forge_core::models::Pipeline;
use forge_core::secrets::{connector_token, SecretStore};
use forge_db::Db;
use forge_orchestrator::{Orchestrator, Scheduler, Trigger};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Période de la boucle des déclencheurs.
const TICK: Duration = Duration::from_secs(20);
/// Intervalle entre deux lectures d'un canal Slack ou d'une boîte aux lettres.
const POLL: Duration = Duration::from_secs(60);
/// Fenêtre pendant laquelle une planification « à heure fixe » peut encore partir.
const DAILY_WINDOW_MIN: i64 = 10;
const MAX_FILE_BYTES: u64 = 200 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
pub const DEFAULT_WEBHOOK_PORT: u16 = 4517;
/// Clé du jeton de webhook dans le trousseau.
pub const WEBHOOK_SECRET: &str = "webhook:token";

fn start(orch: &Arc<Orchestrator>, task: forge_core::models::Task) {
    let orch = orch.clone();
    tokio::spawn(async move {
        if let Err(e) = orch.execute_task(&task).await {
            tracing::error!(task = %task.id, error = %e, "triggered task error");
        }
    });
}

/// Lance la boucle des déclencheurs et le serveur de webhook.
pub fn spawn(db: Db, secrets: SecretStore, orch: Arc<Orchestrator>) {
    let (db2, secrets2, orch2) = (db.clone(), secrets.clone(), orch.clone());
    tokio::spawn(async move {
        let mut interval_last: HashMap<String, Instant> = HashMap::new();
        let mut jira_last: HashMap<String, Instant> = HashMap::new();
        let mut poll_last: HashMap<String, Instant> = HashMap::new();
        // Pipelines dont le dernier passage a réussi (leur éventuelle erreur affichée est déjà effacée).
        let mut healthy: HashSet<String> = HashSet::new();
        let mut ticker = tokio::time::interval(TICK);
        loop {
            ticker.tick().await;
            let pipelines = match db.list_pipelines().await {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(error = %e, "trigger loop: cannot list pipelines");
                    continue;
                }
            };
            let mut has_jira = false;
            for p in pipelines.iter().filter(|p| p.enabled) {
                let result = match Trigger::parse(&p.trigger) {
                    Trigger::Schedule { every_minutes, at, input } => {
                        schedule_tick(&db, &orch, p, every_minutes, at.as_deref(), &input, &mut interval_last).await
                    }
                    Trigger::FolderWatch { path } => folder_tick(&db, &orch, p, &path).await,
                    Trigger::JiraPoll { .. } => {
                        has_jira = true;
                        Ok(())
                    }
                    Trigger::Slack { channel, keyword, reply } => {
                        if !poll_due(&mut poll_last, &p.id) {
                            continue;
                        }
                        let t = crate::slack::SlackTrigger { channel: &channel, keyword: &keyword, reply };
                        crate::slack::tick(&db, &secrets, &orch, p, &t).await.map(|_| ())
                    }
                    Trigger::Email { host, port, user, folder, from_contains, subject_contains } => {
                        if !poll_due(&mut poll_last, &p.id) {
                            continue;
                        }
                        let t = crate::email::EmailTrigger { host: &host, port, user: &user, folder: &folder, from_contains: &from_contains, subject_contains: &subject_contains };
                        crate::email::tick(&db, &secrets, &orch, p, &t).await.map(|_| ())
                    }
                    Trigger::Manual | Trigger::Webhook {} => Ok(()),
                };
                // L'erreur est notée pour le studio, et effacée au premier passage réussi.
                match result {
                    Err(e) => {
                        tracing::warn!(pipeline = %p.name, error = %e, "trigger failed");
                        let _ = db.set_setting(&status_key(&p.id), &json!({ "at": chrono::Utc::now(), "error": e.to_string() })).await;
                        healthy.remove(&p.id);
                    }
                    Ok(()) => {
                        if healthy.insert(p.id.clone()) {
                            let _ = db.set_setting(&status_key(&p.id), &Value::Null).await;
                        }
                    }
                }
            }
            // Les pipelines qui ne sont plus planifiés ne gardent pas d'état.
            interval_last.retain(|id, _| pipelines.iter().any(|p| &p.id == id && p.enabled));
            poll_last.retain(|id, _| pipelines.iter().any(|p| &p.id == id && p.enabled));

            if has_jira
                && let Some(tracker) = jira_tracker(&db, &secrets).await {
                    let scheduler = Scheduler::new(orch.clone(), Arc::new(tracker), TICK);
                    if let Err(e) = scheduler.poll_once(&mut jira_last).await {
                        tracing::warn!(error = %e, "jira poll failed");
                    }
                }
        }
    });
    tokio::spawn(webhook_server(db2, secrets2, orch2));
}

/// Réglage où la dernière erreur du déclencheur d'un pipeline est notée, pour l'afficher dans le studio.
pub fn status_key(pipeline_id: &str) -> String {
    format!("trigger_status:{pipeline_id}")
}

/// Vrai une fois par [`POLL`] et par pipeline (et dès le premier passage).
fn poll_due(last: &mut HashMap<String, Instant>, pipeline_id: &str) -> bool {
    match last.get(pipeline_id) {
        Some(at) if at.elapsed() < POLL => false,
        _ => {
            last.insert(pipeline_id.to_owned(), Instant::now());
            true
        }
    }
}

async fn jira_tracker(db: &Db, secrets: &SecretStore) -> Option<JiraClient> {
    let cfg = db.get_setting("jira").await.ok().flatten()?;
    let field = |k: &str| cfg.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let token = secrets.get(&connector_token("jira")).await.ok()?;
    Some(JiraClient::new(&field("base_url")?, &field("email")?, &token))
}

// ---------------------------------------------------------------- planification

async fn schedule_tick(
    db: &Db,
    orch: &Arc<Orchestrator>,
    p: &Pipeline,
    every_minutes: Option<u64>,
    at: Option<&str>,
    input: &str,
    interval_last: &mut HashMap<String, Instant>,
) -> anyhow::Result<()> {
    let mut due = false;
    if let Some(m) = every_minutes.filter(|m| *m > 0) {
        // Le compteur démarre quand le pipeline est vu pour la première fois (pas de rafale au lancement).
        let last = interval_last.entry(p.id.clone()).or_insert_with(Instant::now);
        if last.elapsed() >= Duration::from_secs(m * 60) {
            *last = Instant::now();
            due = true;
        }
    }
    if let Some(time) = at.and_then(|t| NaiveTime::parse_from_str(t.trim(), "%H:%M").ok()) {
        let now = Local::now();
        let today = now.date_naive().to_string();
        let since = now.time().signed_duration_since(time).num_minutes();
        let key = format!("trigger_state:{}", p.id);
        let fired_today = db.get_setting(&key).await?.and_then(|v| v.get("last_day").and_then(Value::as_str).map(str::to_owned)).as_deref() == Some(&today);
        if (0..DAILY_WINDOW_MIN).contains(&since) && !fired_today {
            db.set_setting(&key, &json!({"last_day": today})).await?;
            due = true;
        }
    }
    if due {
        let title = format!("{} — planifié {}", p.name, Local::now().format("%d/%m %H:%M"));
        let task = orch.create_task(&p.id, &title, None, input).await?;
        start(orch, task);
    }
    Ok(())
}

// ---------------------------------------------------------------- surveillance de dossier

fn list_files(dir: &Path) -> std::io::Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let meta = e.metadata()?;
        if !meta.is_file() {
            continue;
        }
        let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let name = e.file_name().to_string_lossy().into_owned();
        out.push((name.clone(), format!("{name}|{modified}|{}", meta.len())));
    }
    out.sort();
    Ok(out)
}

/// Un fichier nouveau ou modifié dans le dossier lance une exécution. Le premier passage
/// enregistre l'existant sans rien lancer.
async fn folder_tick(db: &Db, orch: &Arc<Orchestrator>, p: &Pipeline, path: &str) -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(path.trim());
    if !dir.is_dir() {
        anyhow::bail!("dossier surveillé introuvable : {}", dir.display());
    }
    let scan = dir.clone();
    let files = tokio::task::spawn_blocking(move || list_files(&scan)).await??;
    let key = format!("trigger_seen:{}", p.id);
    let state = db.get_setting(&key).await?;
    // L'état est lié au dossier : changer de dossier repart d'un inventaire neuf.
    let known_dir = state.as_ref().and_then(|s| s.get("path")).and_then(Value::as_str) == Some(path.trim());
    let seen: HashSet<String> = state
        .as_ref()
        .filter(|_| known_dir)
        .and_then(|s| s.get("files"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    let first_scan = state.is_none() || !known_dir;

    if !first_scan {
        for (name, sig) in files.iter().filter(|(_, sig)| !seen.contains(sig)) {
            let full = dir.join(name);
            let mut input = format!("Un fichier est arrivé dans le dossier surveillé.\n\nChemin : {}\nSignature : {sig}", full.display());
            if std::fs::metadata(&full).is_ok_and(|m| m.len() <= MAX_FILE_BYTES)
                && let Ok(text) = tokio::fs::read_to_string(&full).await {
                    input.push_str(&format!("\n\n# Contenu de {name}\n{text}"));
                }
            let task = orch.create_task(&p.id, &format!("{} — {name}", p.name), Some(full.display().to_string()), &input).await?;
            start(orch, task);
        }
    }
    let sigs: Vec<&String> = files.iter().map(|(_, s)| s).collect();
    if first_scan || sigs.len() != seen.len() || sigs.iter().any(|s| !seen.contains(*s)) {
        db.set_setting(&key, &json!({"path": path.trim(), "files": sigs})).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------- webhook

pub async fn webhook_port(db: &Db) -> u16 {
    db.get_setting("webhook")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.get("port").and_then(Value::as_u64))
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p >= 1024)
        .unwrap_or(DEFAULT_WEBHOOK_PORT)
}

/// Serveur HTTP local minimal : `POST /hook/<id du pipeline>` avec l'en-tête
/// `X-AgentForge-Token` ; le corps de la requête devient la consigne. Écoute uniquement sur 127.0.0.1.
async fn webhook_server(db: Db, secrets: SecretStore, orch: Arc<Orchestrator>) {
    let port = webhook_port(&db).await;
    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!(port, error = %e, "webhook server not started");
            return;
        }
    };
    tracing::info!(port, "webhook server listening on 127.0.0.1");
    loop {
        let Ok((stream, _)) = listener.accept().await else { continue };
        let (db, secrets, orch) = (db.clone(), secrets.clone(), orch.clone());
        tokio::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(15), handle(stream, db, secrets, orch)).await;
        });
    }
}

async fn respond(stream: &mut TcpStream, status: &str, body: Value) {
    let body = body.to_string();
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(format!("{head}{body}").as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn handle(mut stream: TcpStream, db: Db, secrets: SecretStore, orch: Arc<Orchestrator>) {
    // Lecture de l'en-tête puis du corps (taille bornée).
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match stream.read(&mut chunk).await {
            Ok(n) if n > 0 && buf.len() < 64 * 1024 => buf.extend_from_slice(&chunk[..n]),
            _ => return,
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.lines();
    let mut request = lines.next().unwrap_or_default().split_whitespace();
    let (method, target) = (request.next().unwrap_or_default(), request.next().unwrap_or_default());
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned())))
        .collect();
    let length = headers.get("content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    if length > MAX_BODY_BYTES {
        return respond(&mut stream, "413 Payload Too Large", json!({"error": "corps trop volumineux"})).await;
    }
    let mut body = buf[head_end..].to_vec();
    while body.len() < length {
        match stream.read(&mut chunk).await {
            Ok(n) if n > 0 => body.extend_from_slice(&chunk[..n]),
            _ => break,
        }
    }
    body.truncate(length);

    let path = target.split('?').next().unwrap_or_default();
    let Some(pipeline_id) = path.strip_prefix("/hook/").filter(|id| !id.is_empty()) else {
        return respond(&mut stream, "404 Not Found", json!({"error": "utilisez POST /hook/<id du pipeline>"})).await;
    };
    if method != "POST" {
        return respond(&mut stream, "405 Method Not Allowed", json!({"error": "POST attendu"})).await;
    }
    let given = headers
        .get("x-agentforge-token")
        .cloned()
        .or_else(|| headers.get("authorization").and_then(|a| a.strip_prefix("Bearer ").map(str::to_owned)))
        .unwrap_or_default();
    match fire_webhook(&db, &secrets, &orch, pipeline_id, &given, &body).await {
        Ok(id) => respond(&mut stream, "202 Accepted", json!({"task_id": id})).await,
        Err((code, error)) => {
            let status = match code {
                400 => "400 Bad Request",
                401 => "401 Unauthorized",
                404 => "404 Not Found",
                413 => "413 Payload Too Large",
                _ => "500 Internal Server Error",
            };
            respond(&mut stream, status, json!({"error": error})).await;
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    // Comparaison sans sortie anticipée, pour ne pas renseigner sur le jeton par le temps de réponse.
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Lance le pipeline `pipeline_id` avec le corps de la requête pour consigne et rend l'identifiant de l'exécution.
/// En cas de refus : le code HTTP et le message. Sert au webhook local comme à celui du mode serveur.
pub async fn fire_webhook(db: &Db, secrets: &SecretStore, orch: &Arc<Orchestrator>, pipeline_id: &str, given_token: &str, body: &[u8]) -> Result<String, (u16, String)> {
    // Jeton obligatoire : sans jeton configuré, le webhook est fermé.
    let expected = secrets.get(WEBHOOK_SECRET).await.unwrap_or_default();
    if expected.is_empty() || !same(given_token.trim(), &expected) {
        return Err((401, "jeton absent ou invalide".into()));
    }
    if body.len() > MAX_BODY_BYTES {
        return Err((413, "corps trop volumineux".into()));
    }
    let pipeline = match db.get_pipeline(pipeline_id).await {
        Ok(p) if p.enabled && matches!(Trigger::parse(&p.trigger), Trigger::Webhook {}) => p,
        _ => return Err((404, "pipeline inconnu, inactif ou sans déclencheur webhook".into())),
    };
    let input = String::from_utf8_lossy(body).trim().to_owned();
    if input.is_empty() {
        return Err((400, "le corps de la requête (la consigne) est vide".into()));
    }
    let title = format!("{} — webhook {}", pipeline.name, Local::now().format("%d/%m %H:%M"));
    let task = orch.create_task(&pipeline.id, &title, None, &input).await.map_err(|e| (500, e.to_string()))?;
    let id = task.id.clone();
    start(orch, task);
    Ok(id)
}
