//! Déclencheur Slack : un message posté dans un canal lance une exécution, et le résultat peut être renvoyé dans le fil.
//!
//! Le canal est interrogé périodiquement avec un jeton de bot (`conversations.history`) : aucune adresse publique
//! n'est nécessaire, contrairement aux événements poussés par Slack.

use std::sync::Arc;

use forge_core::models::Pipeline;
use forge_core::secrets::{connector_token, SecretStore};
use forge_db::Db;
use forge_orchestrator::Orchestrator;
use serde_json::{json, Value};

/// Adresse de l'API Slack.
pub const API: &str = "https://slack.com/api";
/// Longueur maximale d'une réponse postée dans le fil.
const MAX_REPLY: usize = 3500;

pub struct SlackTrigger<'a> {
    pub channel: &'a str,
    /// Mot ou expression exigé dans le message ; vide = tous les messages.
    pub keyword: &'a str,
    /// Poster le résultat dans le fil du message.
    pub reply: bool,
}

fn check(body: &Value) -> anyhow::Result<()> {
    if body.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(());
    }
    let code = body.get("error").and_then(Value::as_str).unwrap_or("réponse inattendue");
    let hint = match code {
        "not_in_channel" => " — invitez le bot dans le canal (/invite @nom-du-bot)",
        "channel_not_found" => " — vérifiez l'identifiant du canal (il commence par C)",
        "invalid_auth" | "not_authed" | "token_revoked" => " — le jeton de bot est absent ou invalide",
        "missing_scope" => " — le bot a besoin des droits channels:history (et chat:write pour répondre)",
        _ => "",
    };
    anyhow::bail!("Slack a refusé : {code}{hint}")
}

async fn post(api: &str, token: &str, channel: &str, thread: &str, text: &str) -> anyhow::Result<()> {
    let body: Value = reqwest::Client::new()
        .post(format!("{api}/chat.postMessage"))
        .bearer_auth(token)
        .json(&json!({ "channel": channel, "thread_ts": thread, "text": text }))
        .send()
        .await?
        .json()
        .await?;
    check(&body)
}

fn result_text(task: &forge_core::models::Task) -> String {
    let text = match (&task.output, &task.error) {
        (Some(Value::String(s)), _) => s.clone(),
        (Some(v), _) if !v.is_null() => serde_json::to_string_pretty(v).unwrap_or_default(),
        (_, Some(e)) => format!("L'exécution a échoué : {e}"),
        _ => format!("Exécution terminée ({}).", task.status.as_str()),
    };
    if text.chars().count() > MAX_REPLY { format!("{}…", text.chars().take(MAX_REPLY).collect::<String>()) } else { text }
}

/// Lit les messages arrivés depuis le dernier passage et lance une exécution par message retenu.
/// Le premier passage ne fait que noter l'instant : l'historique du canal ne déclenche rien.
pub async fn tick(db: &Db, secrets: &SecretStore, orch: &Arc<Orchestrator>, p: &Pipeline, t: &SlackTrigger<'_>) -> anyhow::Result<usize> {
    let token = token(secrets).await?;
    poll(db, orch, p, t, &token, API).await
}

async fn token(secrets: &SecretStore) -> anyhow::Result<String> {
    secrets.get(&connector_token("slack")).await.map_err(|_| anyhow::anyhow!("jeton de bot Slack absent (fenêtre Déclencheur du pipeline)"))
}

/// Vérifie que le jeton enregistré permet de lire le canal.
pub async fn test(secrets: &SecretStore, channel: &str) -> anyhow::Result<String> {
    let token = token(secrets).await?;
    let body: Value = reqwest::Client::new().get(format!("{API}/conversations.history")).bearer_auth(&token).query(&[("channel", channel.trim()), ("limit", "1")]).send().await?.json().await?;
    check(&body)?;
    Ok(format!("Le bot lit bien le canal {}.", channel.trim()))
}

async fn poll(db: &Db, orch: &Arc<Orchestrator>, p: &Pipeline, t: &SlackTrigger<'_>, token: &str, api: &str) -> anyhow::Result<usize> {
    let channel = t.channel.trim();
    let key = format!("trigger_slack:{}", p.id);
    let state = db.get_setting(&key).await?;
    let last = state.as_ref().filter(|s| s.get("channel").and_then(Value::as_str) == Some(channel)).and_then(|s| s.get("last_ts")).and_then(Value::as_str).map(str::to_owned);
    let Some(last) = last else {
        let now = chrono::Utc::now();
        db.set_setting(&key, &json!({ "channel": channel, "last_ts": format!("{}.{:06}", now.timestamp(), now.timestamp_subsec_micros()) })).await?;
        return Ok(0);
    };

    let body: Value = reqwest::Client::new()
        .get(format!("{api}/conversations.history"))
        .bearer_auth(token)
        .query(&[("channel", channel), ("oldest", last.as_str()), ("limit", "20")])
        .send()
        .await?
        .json()
        .await?;
    check(&body)?;
    // Slack rend les messages du plus récent au plus ancien : on les traite dans l'ordre d'arrivée.
    let mut messages: Vec<&Value> = body.get("messages").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default();
    messages.reverse();
    let keyword = t.keyword.trim().to_lowercase();
    let mut newest = last.clone();
    let mut started = 0;
    for m in messages {
        let field = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or_default();
        let (ts, text) = (field("ts").to_owned(), field("text").trim().to_owned());
        if ts.is_empty() || ts.as_str() <= last.as_str() {
            continue;
        }
        if ts > newest {
            newest.clone_from(&ts);
        }
        // Ni les messages de bots (dont nos propres réponses), ni les arrivées et départs, ni les réponses dans un fil.
        let in_thread = m.get("thread_ts").and_then(Value::as_str).is_some_and(|parent| parent != ts);
        if text.is_empty() || m.get("subtype").is_some() || m.get("bot_id").is_some() || in_thread || (!keyword.is_empty() && !text.to_lowercase().contains(&keyword)) {
            continue;
        }
        let reference = format!("slack:{channel}:{ts}");
        if db.task_exists_for_ref(&p.id, &reference).await? {
            continue;
        }
        let input = format!("Message Slack reçu dans le canal {channel}, de l'utilisateur {} :\n\n{text}", field("user"));
        let title: String = format!("{} — Slack : {}", p.name, text.chars().take(60).collect::<String>());
        let task = orch.create_task(&p.id, &title, Some(reference), &input).await?;
        started += 1;
        let (orch, db, token, api, channel, reply) = (orch.clone(), db.clone(), token.to_owned(), api.to_owned(), channel.to_owned(), t.reply);
        tokio::spawn(async move {
            if let Err(e) = orch.execute_task(&task).await {
                tracing::error!(task = %task.id, error = %e, "triggered task error");
            }
            if !reply {
                return;
            }
            let Ok(done) = db.get_task(&task.id).await else { return };
            if let Err(e) = post(&api, &token, &channel, &ts, &result_text(&done)).await {
                tracing::warn!(task = %task.id, error = %e, "slack reply failed");
            }
        });
    }
    if newest != last {
        db.set_setting(&key, &json!({ "channel": channel, "last_ts": newest })).await?;
    }
    Ok(started)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::sync::Mutex;

    use axum::routing::{get, post};
    use axum::{Json, Router};
    use forge_core::models::{Agent, AgentOptions, LlmProvider, NodeConfig};

    use super::*;

    /// Bout en bout sans modèle : un faux Slack, un pipeline fait d'un nœud « transformation ».
    #[tokio::test]
    async fn a_channel_message_starts_a_run_and_gets_its_answer_in_the_thread() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = crate::Runtime::init(dir.path()).await.unwrap();
        let now = chrono::Utc::now();
        let node = runtime
            .db
            .create_agent(&Agent {
                id: String::new(), name: "Gabarit".into(), role: "nœud".into(), system_prompt: String::new(), provider: LlmProvider::Ollama,
                model: "aucun".into(), temperature: 0.0, max_iterations: 1, pos_x: 0.0, pos_y: 0.0, created_at: now, updated_at: now,
            })
            .await
            .unwrap();
        let options = AgentOptions { node: Some(NodeConfig::Transform { template: "Bien reçu.".into() }), ..AgentOptions::default() };
        runtime.db.set_agent_options(&node.id, &options).await.unwrap();
        let p = runtime.db.create_pipeline(&Pipeline { id: String::new(), name: "Accueil".into(), description: String::new(), enabled: true, trigger: json!({}), created_at: now }).await.unwrap();
        runtime.db.add_pipeline_agent(&p.id, &node.id).await.unwrap();

        let posted: Arc<Mutex<Vec<Value>>> = Arc::default();
        let sink = posted.clone();
        let app = Router::new()
            .route(
                "/conversations.history",
                get(|| async {
                    Json(json!({ "ok": true, "messages": [
                        { "ts": "300.000200", "user": "U1", "text": "Bonjour agent, une question" },
                        { "ts": "250.000000", "bot_id": "B1", "text": "agent : réponse d'un bot" },
                        { "ts": "200.000100", "user": "U2", "text": "hors sujet" },
                    ]}))
                }),
            )
            .route(
                "/chat.postMessage",
                post(move |Json(body): Json<Value>| async move {
                    sink.lock().unwrap().push(body);
                    Json(json!({ "ok": true }))
                }),
            );
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let t = SlackTrigger { channel: "C123", keyword: "Agent", reply: true };
        // Premier passage : l'historique du canal ne déclenche rien.
        assert_eq!(poll(&runtime.db, &runtime.orchestrator, &p, &t, "xoxb-test", &api).await.unwrap(), 0);
        runtime.db.set_setting(&format!("trigger_slack:{}", p.id), &json!({ "channel": "C123", "last_ts": "100.000000" })).await.unwrap();

        // Seul le message d'une personne contenant le mot-clé lance une exécution.
        assert_eq!(poll(&runtime.db, &runtime.orchestrator, &p, &t, "xoxb-test", &api).await.unwrap(), 1);
        for _ in 0..100 {
            if !posted.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let replies = posted.lock().unwrap().clone();
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!((replies[0]["channel"].as_str(), replies[0]["thread_ts"].as_str()), (Some("C123"), Some("300.000200")));
        assert!(replies[0]["text"].as_str().unwrap().contains("Bien reçu."), "{replies:?}");

        // Les mêmes messages ne relancent rien.
        assert_eq!(poll(&runtime.db, &runtime.orchestrator, &p, &t, "xoxb-test", &api).await.unwrap(), 0);
        assert_eq!(runtime.db.list_tasks(10).await.unwrap().len(), 1);
    }

    #[test]
    fn refusals_explain_what_to_fix() {
        let e = check(&json!({ "ok": false, "error": "not_in_channel" })).unwrap_err().to_string();
        assert!(e.contains("invitez le bot"), "{e}");
        assert!(check(&json!({ "ok": true })).is_ok());
    }
}
