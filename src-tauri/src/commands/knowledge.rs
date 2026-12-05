use forge_core::llm::{client_for, ChatMessage};
use forge_core::models::{KnowledgeBase, KnowledgeScope};
use forge_rag::{ChatEvent, IndexProgress, IndexReport, KbSource};
use tauri::ipc::Channel;
use tauri::State;
use tokio::sync::mpsc::unbounded_channel;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub async fn kb_list(state: State<'_, AppState>) -> CommandResult<Vec<KnowledgeBase>> {
    Ok(state.db.list_knowledge_bases().await?)
}

#[tauri::command]
pub async fn kb_list_for_agent(state: State<'_, AppState>, agent_id: String) -> CommandResult<Vec<KnowledgeBase>> {
    Ok(state.db.knowledge_bases_for_agent(&agent_id).await?)
}

/// `embedding_spec` : `ollama:nomic-embed-text`, `openai:text-embedding-3-small` ou `hash:256`.
#[tauri::command]
pub async fn kb_create(
    state: State<'_, AppState>,
    name: String,
    scope: KnowledgeScope,
    owner_id: Option<String>,
    source: KbSource,
    embedding_spec: String,
) -> CommandResult<KnowledgeBase> {
    Ok(state.rag.create_knowledge_base(&name, scope, owner_id, &source, &embedding_spec).await?)
}

/// Modifie une base de connaissance (nom, source, modèle d'embedding). Un changement de modèle vide l'index.
#[tauri::command]
pub async fn kb_update(state: State<'_, AppState>, kb_id: String, name: String, source: KbSource, embedding_spec: String) -> CommandResult<KnowledgeBase> {
    Ok(state.rag.update_knowledge_base(&kb_id, &name, &source, &embedding_spec).await?)
}

/// Indexe la base ; l'avancement arrive sur `on_progress` (parcours, puis fichiers traités et débit).
#[tauri::command]
pub async fn kb_index(state: State<'_, AppState>, kb_id: String, on_progress: Channel<IndexProgress>) -> CommandResult<IndexReport> {
    let (tx, mut rx) = unbounded_channel::<IndexProgress>();
    let relay = tauri::async_runtime::spawn(async move {
        while let Some(p) = rx.recv().await {
            if on_progress.send(p).is_err() {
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
#[tauri::command]
pub async fn kb_index_cancel(state: State<'_, AppState>, kb_id: String) -> CommandResult<()> {
    state.rag.cancel_index(&kb_id);
    Ok(())
}

/// Volumes indexés par base : `{ kb_id: [fichiers, extraits] }`.
#[tauri::command]
pub async fn kb_stats_all(state: State<'_, AppState>) -> CommandResult<std::collections::HashMap<String, (i64, i64)>> {
    let mut map = std::collections::HashMap::new();
    for kb in state.db.list_knowledge_bases().await? {
        map.insert(kb.id.clone(), state.db.kb_stats(&kb.id).await?);
    }
    Ok(map)
}

/// Agents auxquels chaque base est attribuée : `{ kb_id: [agent_id, …] }`.
#[tauri::command]
pub async fn kb_agents_all(state: State<'_, AppState>) -> CommandResult<std::collections::HashMap<String, Vec<String>>> {
    let mut map: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for (kb, agent) in state.db.kb_agent_links().await? {
        map.entry(kb).or_default().push(agent);
    }
    Ok(map)
}

#[tauri::command]
pub async fn kb_agents_set(state: State<'_, AppState>, kb_id: String, agent_ids: Vec<String>) -> CommandResult<()> {
    Ok(state.db.set_kb_agents(&kb_id, &agent_ids).await?)
}

#[tauri::command]
pub async fn kb_delete(state: State<'_, AppState>, kb_id: String) -> CommandResult<()> {
    Ok(state.rag.delete_knowledge_base(&kb_id).await?)
}

/// Interroge un agent sur sa base de connaissance. Les sources, fragments de réponse et la fin
/// arrivent sur `on_event` ; la commande renvoie la réponse complète.
#[tauri::command]
pub async fn chat_send(
    state: State<'_, AppState>,
    agent_id: String,
    history: Vec<ChatMessage>,
    question: String,
    on_event: Channel<ChatEvent>,
) -> CommandResult<String> {
    let agent = state.db.get_agent(&agent_id).await?;
    let llm = client_for(agent.provider, &state.secrets).await?;

    let (tx, mut rx) = unbounded_channel::<ChatEvent>();
    let relay = tauri::async_runtime::spawn(async move {
        while let Some(event) = rx.recv().await {
            if let Err(e) = on_event.send(event) {
                tracing::warn!(error = %e, "chat channel closed");
                break;
            }
        }
    });
    let result = state.rag.chat_stream(&agent, llm.as_ref(), history, &question, &tx).await;
    drop(tx);
    if let Err(e) = relay.await {
        tracing::warn!(error = %e, "chat relay task failed");
    }
    Ok(result?)
}
