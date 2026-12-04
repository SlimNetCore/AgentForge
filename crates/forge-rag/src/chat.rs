//! Chat RAG : récupère les extraits pertinents, les injecte dans le prompt et streame
//! la réponse avec des citations (fichier + lignes).

use forge_core::llm::{ChatMessage, ChatRequest, LlmClient};
use forge_core::models::Agent;
use serde::Serialize;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use ts_rs::TS;

use crate::engine::RagEngine;
use crate::error::RagResult;
use crate::store::Hit;

/// Nombre d'extraits injectés dans le prompt.
const TOP_K: usize = 6;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct Citation {
    /// Numéro [n] utilisé dans la réponse.
    pub index: u32,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub snippet: String,
}

/// Événements streamés vers l'UI (Tauri Channel).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub enum ChatEvent {
    /// Envoyé en premier : les sources retenues.
    Sources { citations: Vec<Citation> },
    Delta { text: String },
    Done {},
    Error { message: String },
}

fn citations(hits: &[Hit]) -> Vec<Citation> {
    hits.iter()
        .enumerate()
        .map(|(i, h)| Citation {
            index: u32::try_from(i + 1).unwrap_or(u32::MAX),
            path: h.path.clone(),
            start_line: u32::try_from(h.start_line).unwrap_or(0),
            end_line: u32::try_from(h.end_line).unwrap_or(0),
            snippet: h.content.chars().take(240).collect(),
        })
        .collect()
}

fn system_prompt(agent: &Agent, hits: &[Hit]) -> String {
    let mut s = format!(
        "Tu es {} ({}).\n{}\n\n\
         Réponds en t'appuyant sur les extraits de la base de connaissance ci-dessous. Cite tes sources avec \
         leur numéro entre crochets, par ex. [1]. Si les extraits ne contiennent pas la réponse, dis-le \
         clairement au lieu d'inventer.\n",
        agent.name, agent.role, agent.system_prompt
    );
    if hits.is_empty() {
        s.push_str("\n(Aucun extrait pertinent n'a été trouvé.)\n");
    }
    for (i, h) in hits.iter().enumerate() {
        s.push_str(&format!(
            "\n[{}] {} (lignes {}-{})\n```\n{}\n```\n",
            i + 1,
            h.path,
            h.start_line,
            h.end_line,
            h.content
        ));
    }
    s
}

impl RagEngine {
    /// Interroge un agent sur sa base de connaissance (bases de l'agent + de ses équipes).
    /// Les événements sont émis sur `events` ; renvoie la réponse complète.
    pub async fn chat_stream(
        &self,
        agent: &Agent,
        llm: &dyn LlmClient,
        history: Vec<ChatMessage>,
        question: &str,
        events: &UnboundedSender<ChatEvent>,
    ) -> RagResult<String> {
        match self.chat_inner(agent, llm, history, question, events).await {
            Ok(answer) => {
                let _ = events.send(ChatEvent::Done {});
                Ok(answer)
            }
            Err(e) => {
                let _ = events.send(ChatEvent::Error { message: e.to_string() });
                Err(e)
            }
        }
    }

    async fn chat_inner(
        &self,
        agent: &Agent,
        llm: &dyn LlmClient,
        history: Vec<ChatMessage>,
        question: &str,
        events: &UnboundedSender<ChatEvent>,
    ) -> RagResult<String> {
        let kb_ids: Vec<String> =
            self.db.knowledge_bases_for_agent(&agent.id).await?.into_iter().map(|kb| kb.id).collect();
        let hits = self.search(&kb_ids, question, TOP_K).await?;
        let _ = events.send(ChatEvent::Sources { citations: citations(&hits) });

        let mut messages = vec![ChatMessage::system(system_prompt(agent, &hits))];
        messages.extend(history);
        messages.push(ChatMessage::user(question));
        let req = ChatRequest { model: agent.model.clone(), temperature: agent.temperature, messages, tools: vec![] };

        let (tx, mut rx) = unbounded_channel::<String>();
        let generate = async move {
            let result = llm.chat_stream(req, &tx).await;
            drop(tx); // ferme le canal : le relais ci-dessous se termine
            result
        };
        let forward = async {
            while let Some(text) = rx.recv().await {
                let _ = events.send(ChatEvent::Delta { text });
            }
        };
        let (result, ()) = tokio::join!(generate, forward);
        Ok(result?.content)
    }
}
