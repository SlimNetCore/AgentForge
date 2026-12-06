use forge_core::llm::{client_for, ChatMessage};
use forge_core::models::{KnowledgeBase, KnowledgeScope};
use forge_rag::{ChatEvent, IndexProgress, IndexReport, KbSource};
use tokio::sync::mpsc::unbounded_channel;

use crate::commands::dispatch::Sink;
use crate::commands::error::CommandResult;
use crate::Runtime;

pub async fn kb_list(state: &Runtime) -> CommandResult<Vec<KnowledgeBase>> {
    Ok(state.db.list_knowledge_bases().await?)
}

pub async fn kb_list_for_agent(state: &Runtime, agent_id: String) -> CommandResult<Vec<KnowledgeBase>> {
    Ok(state.db.knowledge_bases_for_agent(&agent_id).await?)
}

/// `embedding_spec` : `ollama:nomic-embed-text`, `openai:text-embedding-3-small` ou `hash:256`.
pub async fn kb_create(
    state: &Runtime,
    name: String,
    scope: KnowledgeScope,
    owner_id: Option<String>,
    source: KbSource,
    embedding_spec: String,
) -> CommandResult<KnowledgeBase> {
    Ok(state.rag.create_knowledge_base(&name, scope, owner_id, &source, &embedding_spec).await?)
}

/// Ouvre le fichier source d'une citation avec l'application par défaut (ou l'affiche dans son dossier).
/// Le chemin doit rester dans la racine de la base : aucune sortie par `..` ni lien symbolique.
pub async fn kb_open_source(state: &Runtime, kb_id: String, path: String, reveal: bool) -> CommandResult<()> {
    use crate::commands::error::CommandError;
    let kb = state.db.get_knowledge_base(&kb_id).await?;
    let root = match serde_json::from_value::<KbSource>(kb.source.clone()) {
        Ok(KbSource::Folder { path } | KbSource::Git { path }) => std::path::PathBuf::from(path),
        _ => return Err(CommandError::Invalid("cette source n'a pas de fichier local à ouvrir".into())),
    };
    let root = root.canonicalize().map_err(|e| CommandError::Invalid(format!("dossier source introuvable : {e}")))?;
    let file = root.join(&path).canonicalize().map_err(|e| CommandError::Invalid(format!("fichier introuvable ({path}) : {e}")))?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(CommandError::Invalid("chemin hors de la base".into()));
    }
    // `canonicalize` donne un chemin `\\?\C:\…` sous Windows, que l'explorateur n'accepte pas toujours.
    let shown = file.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
    let mut cmd;
    if cfg!(target_os = "windows") {
        cmd = std::process::Command::new("explorer.exe");
        if reveal {
            cmd.arg(format!("/select,{shown}"));
        } else {
            cmd.arg(&shown);
        }
    } else if cfg!(target_os = "macos") {
        cmd = std::process::Command::new("open");
        if reveal {
            cmd.arg("-R");
        }
        cmd.arg(&shown);
    } else {
        cmd = std::process::Command::new("xdg-open");
        let target = if reveal { file.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or(shown.clone()) } else { shown.clone() };
        cmd.arg(target);
    }
    cmd.spawn().map_err(|e| CommandError::Invalid(format!("ouverture impossible : {e}")))?;
    Ok(())
}

/// Modifie une base de connaissance (nom, source, modèle d'embedding). Un changement de modèle vide l'index.
pub async fn kb_update(state: &Runtime, kb_id: String, name: String, source: KbSource, embedding_spec: String) -> CommandResult<KnowledgeBase> {
    Ok(state.rag.update_knowledge_base(&kb_id, &name, &source, &embedding_spec).await?)
}

/// Indexe la base ; l'avancement arrive sur `on_progress` (parcours, puis fichiers traités et débit).
pub async fn kb_index(state: &Runtime, kb_id: String, on_progress: Sink) -> CommandResult<IndexReport> {
    let (tx, mut rx) = unbounded_channel::<IndexProgress>();
    let relay = tokio::spawn(async move {
        while let Some(p) = rx.recv().await {
            if !serde_json::to_value(&p).is_ok_and(|v| on_progress(v)) {
                break;
            }
        }
    });
    let result = state.rag.index_with(&kb_id, Some(&tx)).await;
    drop(tx);
    let _ = relay.await;
    Ok(result?)
}

/// Arrête l'indexation en cours : ce qui est déjà indexé reste acquis, la suivante reprendra la suite.
pub async fn kb_index_cancel(state: &Runtime, kb_id: String) -> CommandResult<()> {
    state.rag.cancel_index(&kb_id);
    Ok(())
}

/// Volumes indexés par base : `{ kb_id: [fichiers, extraits] }`.
pub async fn kb_stats_all(state: &Runtime) -> CommandResult<std::collections::HashMap<String, (i64, i64)>> {
    let mut map = std::collections::HashMap::new();
    for kb in state.db.list_knowledge_bases().await? {
        map.insert(kb.id.clone(), state.db.kb_stats(&kb.id).await?);
    }
    Ok(map)
}

/// Agents auxquels chaque base est attribuée : `{ kb_id: [agent_id, …] }`.
pub async fn kb_agents_all(state: &Runtime) -> CommandResult<std::collections::HashMap<String, Vec<String>>> {
    let mut map: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for (kb, agent) in state.db.kb_agent_links().await? {
        map.entry(kb).or_default().push(agent);
    }
    Ok(map)
}

pub async fn kb_agents_set(state: &Runtime, kb_id: String, agent_ids: Vec<String>) -> CommandResult<()> {
    Ok(state.db.set_kb_agents(&kb_id, &agent_ids).await?)
}

pub async fn kb_delete(state: &Runtime, kb_id: String) -> CommandResult<()> {
    Ok(state.rag.delete_knowledge_base(&kb_id).await?)
}

/// Fichiers indexés que l'agent peut interroger (pour le filtre du chat).
pub async fn chat_files(state: &Runtime, agent_id: String) -> CommandResult<Vec<String>> {
    let ids: Vec<String> = state.db.knowledge_bases_for_agent(&agent_id).await?.into_iter().map(|kb| kb.id).collect();
    Ok(state.rag.list_files(&ids).await?)
}

/// Réponses en cours d'un chat : identifiant de requête → (demandeur, signal d'arrêt). Seul le demandeur arrête.
type Running = std::collections::HashMap<String, (String, std::sync::Arc<tokio::sync::Notify>)>;

fn running() -> &'static std::sync::Mutex<Running> {
    static RUNNING: std::sync::OnceLock<std::sync::Mutex<Running>> = std::sync::OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

/// Inscription d'une réponse en cours ; elle disparaît du registre quand la réponse se termine, quelle que soit l'issue.
struct RunningGuard(String);

impl RunningGuard {
    fn register(request_id: &str, requester: &str) -> (Self, std::sync::Arc<tokio::sync::Notify>) {
        let stop = std::sync::Arc::new(tokio::sync::Notify::new());
        if let Ok(mut map) = running().lock() {
            map.insert(request_id.to_owned(), (requester.to_owned(), stop.clone()));
        }
        (Self(request_id.to_owned()), stop)
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = running().lock() {
            map.remove(&self.0);
        }
    }
}

/// Arrête la réponse `request_id` si `requester` l'a demandée ; `false` sinon (inconnue, finie, ou d'un autre).
pub fn chat_cancel(request_id: &str, requester: &str) -> bool {
    let Ok(map) = running().lock() else { return false };
    match map.get(request_id) {
        Some((owner, stop)) if owner == requester => {
            stop.notify_one();
            true
        }
        _ => false,
    }
}

/// Réglages d'une question posée à la base de connaissance.
#[derive(Default)]
pub struct ChatOptions {
    pub files: Vec<String>,
    pub wide: bool,
    /// Bases choisies (vide = toutes celles de l'agent).
    pub kbs: Vec<String>,
    pub rerank: bool,
    /// Identifiant de requête et demandeur, pour pouvoir arrêter la réponse.
    pub request: Option<(String, String)>,
}

/// Interroge un agent sur sa base de connaissance. Les sources, fragments de réponse et la fin
/// arrivent sur `on_event` ; la commande renvoie la réponse complète (vide si elle a été arrêtée).
pub async fn chat_send(
    state: &Runtime,
    agent_id: String,
    history: Vec<ChatMessage>,
    question: String,
    options: ChatOptions,
    on_event: Sink,
) -> CommandResult<String> {
    let agent = state.db.get_agent(&agent_id).await?;
    let llm = client_for(agent.provider, &state.secrets).await?;

    let (tx, mut rx) = unbounded_channel::<ChatEvent>();
    let relay = tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if !serde_json::to_value(&event).is_ok_and(|v| on_event(v)) {
                break;
            }
        }
    });
    let scope = forge_rag::ChatScope { files: &options.files, wide: options.wide, kbs: &options.kbs, rerank: options.rerank };
    let registered = options.request.as_ref().map(|(id, who)| RunningGuard::register(id, who));
    let run = state.rag.chat_stream(&agent, llm.as_ref(), history, &question, scope, &tx);
    let result = match &registered {
        Some((_, stop)) => tokio::select! {
            r = run => r,
            () = stop.notified() => {
                // La génération est coupée ici : le flux du modèle est abandonné, rien ne tourne en arrière-plan.
                let _ = tx.send(ChatEvent::Done {});
                Ok(String::new())
            }
        },
        None => run.await,
    };
    drop(registered);
    drop(tx);
    if let Err(e) = relay.await {
        tracing::warn!(error = %e, "chat relay task failed");
    }
    Ok(result?)
}

#[cfg(test)]
mod chat_cancel_tests {
    use super::*;

    #[test]
    fn only_the_requester_stops_a_running_answer_and_the_registry_is_cleared_after() {
        let (guard, stop) = RunningGuard::register("req-1", "sara");
        assert!(!chat_cancel("req-1", "paul"), "un autre membre n'arrête pas la réponse");
        assert!(!chat_cancel("inconnue", "sara"));
        assert!(chat_cancel("req-1", "sara"));
        drop(stop);
        drop(guard);
        assert!(!chat_cancel("req-1", "sara"), "la réponse est finie : plus rien à arrêter");
    }

    #[tokio::test]
    async fn a_cancel_requested_before_the_wait_is_not_lost() {
        let (_guard, stop) = RunningGuard::register("req-2", "sara");
        assert!(chat_cancel("req-2", "sara"));
        let waited = tokio::time::timeout(std::time::Duration::from_secs(1), stop.notified()).await;
        assert!(waited.is_ok());
    }
}
