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
const TOP_K: usize = 10;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub struct Citation {
    /// Numéro [n] utilisé dans la réponse.
    pub index: u32,
    /// Base d'où vient l'extrait (pour ouvrir le fichier source).
    pub kb_id: String,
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
            kb_id: h.kb_id.clone(),
            path: h.path.clone(),
            start_line: u32::try_from(h.start_line).unwrap_or(0),
            end_line: u32::try_from(h.end_line).unwrap_or(0),
            snippet: h.content.chars().take(1200).collect(),
        })
        .collect()
}

fn system_prompt(agent: &Agent, hits: &[Hit]) -> String {
    let mut s = format!(
        "Tu es {} ({}).
{}

         Tu réponds à partir des extraits de la base de connaissance ci-dessous, avec précision.
         - Lis tous les extraits avant de répondre ; si l'un d'eux contient la question ou le passage visé,          appuie-toi dessus et cite-le (numéro entre crochets, par ex. [1]).
         - Quand la question est une affirmation, un énoncé de quiz ou une citation, cherche ce passage exact dans          les extraits, rapporte ce qu'ils disent (y compris la bonne réponse si elle y figure) puis conclus nettement.
         - Sois affirmatif quand les extraits le permettent ; n'écris « je ne peux pas confirmer » que si aucun extrait          ne traite du sujet, et dis alors précisément ce qui manque.
         - N'attribue à un extrait que ce qu'il contient réellement ; ne complète pas avec des connaissances extérieures          sans l'indiquer clairement.
",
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
        files: &[String],
        events: &UnboundedSender<ChatEvent>,
    ) -> RagResult<String> {
        match self.chat_inner(agent, llm, history, question, files, events).await {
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
        files: &[String],
        events: &UnboundedSender<ChatEvent>,
    ) -> RagResult<String> {
        let kb_ids: Vec<String> =
            self.db.knowledge_bases_for_agent(&agent.id).await?.into_iter().map(|kb| kb.id).collect();
        let hits = self.search_in(&kb_ids, question, TOP_K, files).await?;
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

/// Outil d'agent : recherche dans les bases de connaissance qui lui sont attribuées.
pub fn knowledge_search_tool(engine: std::sync::Arc<RagEngine>, kb_ids: Vec<String>, names: &str) -> std::sync::Arc<dyn forge_core::runtime::Tool> {
    let schema = serde_json::json!({
        "type": "object",
        "properties": {
            "query": {"type": "string", "description": "Question ou mots-clés à chercher"},
            "k": {"type": "integer", "description": "Nombre d'extraits voulus (1 à 20, 6 par défaut)"}
        },
        "required": ["query"]
    });
    forge_connectors::tools::raw_tool(
        "knowledge_search",
        &format!("Cherche dans tes bases de connaissance ({names}) et renvoie les extraits les plus pertinents avec leur fichier et leurs lignes. À utiliser avant de répondre sur un sujet couvert par ces documents."),
        schema,
        move |args| {
            let (engine, kb_ids) = (engine.clone(), kb_ids.clone());
            async move {
                let query = args.get("query").and_then(serde_json::Value::as_str).map(str::trim).filter(|q| !q.is_empty()).ok_or("argument « query » manquant")?.to_owned();
                let k = args.get("k").and_then(serde_json::Value::as_u64).map_or(TOP_K, |n| usize::try_from(n).unwrap_or(TOP_K).clamp(1, 20));
                let hits = engine.search(&kb_ids, &query, k).await.map_err(|e| e.to_string())?;
                if hits.is_empty() {
                    return Ok("Aucun extrait trouvé pour cette recherche.".to_owned());
                }
                Ok(hits.iter().enumerate().map(|(i, h)| format!("[{}] {} (lignes {}-{})\n{}", i + 1, h.path, h.start_line, h.end_line, h.content)).collect::<Vec<_>>().join("\n\n"))
            }
        },
    )
}
