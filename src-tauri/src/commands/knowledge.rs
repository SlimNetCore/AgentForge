use forge_core::llm::{client_for, ChatMessage};
use forge_core::models::{KnowledgeBase, KnowledgeScope};
use forge_rag::{ChatEvent, IndexReport, KbSource};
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

#[tauri::command]
pub async fn kb_index(state: State<'_, AppState>, kb_id: String) -> CommandResult<IndexReport> {
    Ok(state.rag.index(&kb_id).await?)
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
