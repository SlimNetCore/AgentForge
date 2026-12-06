//! Relais de l'abonnement personnel : sur un espace d'équipe, les appels au modèle d'une exécution lancée par un membre
//! passent par l'application de ce membre (son CLI `claude`), jamais par l'abonnement d'un autre.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use forge_core::llm::{ChatRequest, ChatResponse, ClaudeCodeClient, LlmClient};
use forge_core::{CoreError, CoreResult};
use forge_db::Db;
use forge_orchestrator::PersonalLlm;
use serde_json::{json, Value};
use tokio::sync::{mpsc::UnboundedSender, oneshot};

/// Durée maximale d'un appel relayé (celle du CLI).
const CALL_TIMEOUT: Duration = Duration::from_secs(900);
/// Taille maximale d'une réponse relayée.
const MAX_REPLY_BYTES: usize = 4_000_000;
/// Le lanceur est noté juste après la création de l'exécution : on lui laisse un instant avant de conclure « déclencheur ».
const STARTER_WAIT: [Duration; 4] = [Duration::from_millis(100), Duration::from_millis(200), Duration::from_millis(400), Duration::from_millis(800)];

struct Conn {
    user: String,
    tx: UnboundedSender<Value>,
}

struct Pending {
    conn: u64,
    done: oneshot::Sender<Result<ChatResponse, String>>,
}

#[derive(Default)]
struct Inner {
    next: u64,
    conns: HashMap<u64, Conn>,
    pending: HashMap<String, Pending>,
}

/// Connexions des applications de bureau qui offrent l'abonnement de leur membre, et requêtes en attente de réponse.
pub struct RelayHub {
    db: Db,
    me: Weak<RelayHub>,
    inner: Mutex<Inner>,
}

impl RelayHub {
    pub fn new(db: Db) -> Arc<Self> {
        Arc::new_cyclic(|me| Self { db, me: me.clone(), inner: Mutex::default() })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Une application de bureau offre l'abonnement de `user`. Les requêtes lui arrivent sur `tx`.
    pub fn register(&self, user: &str, tx: UnboundedSender<Value>) -> u64 {
        let mut inner = self.lock();
        inner.next += 1;
        let id = inner.next;
        inner.conns.insert(id, Conn { user: user.to_owned(), tx });
        id
    }

    /// La connexion se termine : ses requêtes en attente échouent tout de suite.
    pub fn unregister(&self, conn: u64) {
        let failed: Vec<Pending> = {
            let mut inner = self.lock();
            inner.conns.remove(&conn);
            let ids: Vec<String> = inner.pending.iter().filter(|(_, p)| p.conn == conn).map(|(id, _)| id.clone()).collect();
            ids.into_iter().filter_map(|id| inner.pending.remove(&id)).collect()
        };
        for p in failed {
            let _ = p.done.send(Err("la connexion avec votre application s'est interrompue pendant l'appel au modèle".into()));
        }
    }

    /// Réponse d'une application. Elle n'est prise en compte que si la requête a été envoyée à CETTE connexion ;
    /// une réponse inconnue ou en double est ignorée.
    pub fn reply(&self, conn: u64, id: &str, result: Result<ChatResponse, String>) {
        let pending = {
            let mut inner = self.lock();
            match inner.pending.get(id) {
                Some(p) if p.conn == conn => inner.pending.remove(id),
                _ => None,
            }
        };
        let Some(pending) = pending else { return };
        let result = result.and_then(|r| if r.content.len() > MAX_REPLY_BYTES { Err("réponse du modèle trop volumineuse".into()) } else { Ok(r) });
        let _ = pending.done.send(result);
    }

    pub fn pending_count(&self) -> usize {
        self.lock().pending.len()
    }

    fn connection_of(&self, user: &str) -> Option<u64> {
        // La plus récente : l'application ouverte en dernier.
        self.lock().conns.iter().filter(|(_, c)| c.user == user).map(|(id, _)| *id).max()
    }

    async fn request(&self, user: &str, req: ChatRequest) -> Result<ChatResponse, String> {
        let id = forge_db::new_id();
        let (done, wait) = oneshot::channel();
        {
            let mut inner = self.lock();
            let Some((conn, tx)) = inner.conns.iter().filter(|(_, c)| c.user == user).max_by_key(|(id, _)| **id).map(|(id, c)| (*id, c.tx.clone())) else {
                return Err(NOT_CONNECTED.into());
            };
            let message = json!({ "t": "llm_request", "id": id, "req": req });
            if tx.send(message).is_err() {
                return Err(NOT_CONNECTED.into());
            }
            inner.pending.insert(id.clone(), Pending { conn, done });
        }
        let outcome = tokio::time::timeout(CALL_TIMEOUT, wait).await;
        self.lock().pending.remove(&id);
        match outcome {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("l'appel au modèle a été abandonné".into()),
            Err(_) => Err("votre application n'a pas répondu à temps".into()),
        }
    }
}

const NOT_CONNECTED: &str = "Votre application de bureau n'est pas connectée à l'espace (ou son CLI « claude » n'est pas installé et connecté) : ouvrez-la, ou choisissez un fournisseur avec une clé d'API";

/// Client du modèle d'une exécution : chaque appel est relayé à l'application du membre qui l'a lancée.
struct RelayClient {
    hub: Arc<RelayHub>,
    user: String,
}

#[async_trait]
impl LlmClient for RelayClient {
    async fn chat(&self, req: ChatRequest) -> CoreResult<ChatResponse> {
        self.hub.request(&self.user, req).await.map_err(CoreError::Llm)
    }
}

#[async_trait]
impl PersonalLlm for RelayHub {
    async fn client(&self, task_id: &str) -> Result<Box<dyn LlmClient>, String> {
        // Application locale (aucun compte) : le CLI du poste, comme avant.
        if self.db.user_count().await.map_err(|e| e.to_string())? == 0 {
            return Ok(Box::new(ClaudeCodeClient::new()));
        }
        let mut starter = self.db.task_started_user(task_id).await.map_err(|e| e.to_string())?;
        for wait in STARTER_WAIT {
            if starter.is_some() {
                break;
            }
            tokio::time::sleep(wait).await;
            starter = self.db.task_started_user(task_id).await.map_err(|e| e.to_string())?;
        }
        let Some(user) = starter else {
            return Err("Cette exécution n'a pas été lancée par un membre (déclencheur ou clé d'API) : elle ne peut pas utiliser un abonnement personnel. Lancez-la depuis votre application, ou choisissez un fournisseur avec une clé d'API".into());
        };
        if self.connection_of(&user).is_none() {
            return Err(NOT_CONNECTED.into());
        }
        let hub = self.me.upgrade().ok_or("le relais est arrêté")?;
        Ok(Box::new(RelayClient { hub, user }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use forge_core::llm::{ChatMessage, ChatRequest, ChatResponse, LlmClient};
    use forge_db::Db;
    use forge_orchestrator::PersonalLlm;
    use serde_json::Value;
    use tokio::sync::mpsc;

    use super::RelayHub;

    fn request() -> ChatRequest {
        ChatRequest { model: "sonnet".into(), temperature: 0.0, messages: vec![ChatMessage::user("bonjour")], tools: vec![] }
    }

    fn answer(text: &str) -> Result<ChatResponse, String> {
        Ok(ChatResponse { content: text.into(), tool_calls: vec![] })
    }

    /// Espace d'équipe avec un membre (Sara) et une exécution qu'elle a lancée.
    async fn team() -> anyhow::Result<(Db, Arc<RelayHub>, String, String)> {
        let db = Db::open_in_memory().await?;
        let sara = db.user_create("sara@x.fr", "Sara", "operator", "h").await?;
        let task = db.create_task(&forge_core::models::Task { id: String::new(), pipeline_id: None, agent_id: None, title: "t".into(), external_ref: None, status: forge_core::models::TaskStatus::Pending, input: serde_json::json!({}), output: None, error: None, created_at: chrono::Utc::now(), finished_at: None }).await?;
        db.set_task_started_user(&task.id, &sara.id).await?;
        Ok((db.clone(), RelayHub::new(db), sara.id, task.id))
    }

    #[tokio::test]
    async fn a_request_goes_only_to_the_starters_connection_and_the_reply_comes_back() -> anyhow::Result<()> {
        let (_db, hub, sara, task) = team().await?;
        let (tx_sara, mut rx_sara) = mpsc::unbounded_channel::<Value>();
        let (tx_other, mut rx_other) = mpsc::unbounded_channel::<Value>();
        let conn = hub.register(&sara, tx_sara);
        hub.register("amine", tx_other);
        let client = hub.client(&task).await.map_err(anyhow::Error::msg)?;
        let call = tokio::spawn(async move { client.chat(request()).await });
        let sent = rx_sara.recv().await.ok_or_else(|| anyhow::anyhow!("rien reçu"))?;
        assert_eq!(sent["t"], "llm_request");
        assert_eq!(sent["req"]["messages"][0]["content"], "bonjour");
        assert!(rx_other.try_recv().is_err(), "un autre membre ne reçoit rien");
        hub.reply(conn, sent["id"].as_str().unwrap_or_default(), answer("salut"));
        assert_eq!(call.await??.content, "salut");
        Ok(())
    }

    #[tokio::test]
    async fn a_reply_from_another_connection_is_ignored() -> anyhow::Result<()> {
        let (_db, hub, sara, task) = team().await?;
        let (tx_sara, mut rx_sara) = mpsc::unbounded_channel::<Value>();
        let (tx_other, _rx_other) = mpsc::unbounded_channel::<Value>();
        let conn = hub.register(&sara, tx_sara);
        let intruder = hub.register("amine", tx_other);
        let client = hub.client(&task).await.map_err(anyhow::Error::msg)?;
        let call = tokio::spawn(async move { client.chat(request()).await });
        let sent = rx_sara.recv().await.ok_or_else(|| anyhow::anyhow!("rien reçu"))?;
        let id = sent["id"].as_str().unwrap_or_default().to_owned();
        hub.reply(intruder, &id, answer("faux"));
        assert!(!call.is_finished(), "la fausse réponse n'est pas prise en compte");
        hub.reply(conn, &id, answer("vrai"));
        assert_eq!(call.await??.content, "vrai");
        hub.reply(conn, &id, answer("en double"));
        Ok(())
    }

    #[tokio::test]
    async fn a_dropped_connection_fails_its_pending_requests_at_once() -> anyhow::Result<()> {
        let (_db, hub, sara, task) = team().await?;
        let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
        let conn = hub.register(&sara, tx);
        let client = hub.client(&task).await.map_err(anyhow::Error::msg)?;
        let call = tokio::spawn(async move { client.chat(request()).await });
        rx.recv().await;
        hub.unregister(conn);
        let result = tokio::time::timeout(Duration::from_secs(2), call).await??;
        assert!(result.is_err(), "l'appel échoue tout de suite, sans attendre 15 minutes");
        assert_eq!(hub.pending_count(), 0, "rien ne reste en attente");
        Ok(())
    }

    #[tokio::test]
    async fn a_run_without_a_member_starter_is_refused_with_a_clear_message() -> anyhow::Result<()> {
        let (db, hub, _sara, _task) = team().await?;
        let orphan = db.create_task(&forge_core::models::Task { id: String::new(), pipeline_id: None, agent_id: None, title: "t".into(), external_ref: None, status: forge_core::models::TaskStatus::Pending, input: serde_json::json!({}), output: None, error: None, created_at: chrono::Utc::now(), finished_at: None }).await?;
        let Err(message) = hub.client(&orphan.id).await else { anyhow::bail!("devait être refusée") };
        assert!(message.contains("déclencheur") && message.contains("clé d'API"), "{message}");
        Ok(())
    }

    #[tokio::test]
    async fn no_connection_gives_a_clear_message() -> anyhow::Result<()> {
        let (_db, hub, _sara, task) = team().await?;
        let Err(message) = hub.client(&task).await else { anyhow::bail!("devait être refusée") };
        assert!(message.contains("application") && message.contains("connect"), "{message}");
        Ok(())
    }

    #[tokio::test]
    async fn without_any_account_the_local_cli_is_used() -> anyhow::Result<()> {
        let db = Db::open_in_memory().await?;
        let hub = RelayHub::new(db);
        assert!(hub.client("n'importe").await.is_ok(), "application locale : le CLI du poste, comme avant");
        Ok(())
    }
}
