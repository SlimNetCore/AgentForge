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
/// Nombre d'extraits quand l'utilisateur demande « plus de contexte ».
const TOP_K_WIDE: usize = 25;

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

/// Réglages d'une question : fichiers auxquels limiter la recherche (vide = tous) et nombre d'extraits élargi.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChatScope<'a> {
    pub files: &'a [String],
    pub wide: bool,
}

/// Événements streamés vers l'UI (Tauri Channel).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../ui/src/bindings/")]
pub enum ChatEvent {
    /// Question réécrite en question autonome pour la recherche (suivi d'une conversation).
    Rewritten { query: String },
    /// Les sources retenues.
    Sources { citations: Vec<Citation> },
    Delta { text: String },
    Done {},
    Error { message: String },
}

/// Nombre de messages récents donnés au modèle qui réécrit la question.
const REWRITE_CONTEXT_MESSAGES: usize = 6;
const REWRITE_CONTEXT_CHARS: usize = 600;

const REWRITE_SYSTEM: &str = "Tu reformules la dernière question d'un utilisateur en une question autonome, compréhensible sans la conversation, pour une recherche dans une base documentaire. Remplace les pronoms et les renvois (« et pour la prod ? », « celui-ci », « la deuxième ») par ce qu'ils désignent. Garde la langue de l'utilisateur, les noms propres, les termes techniques et les identifiants tels quels. Réponds uniquement par la question reformulée, sur une seule ligne, sans guillemets ni commentaire.";

/// Nettoie la réponse du modèle de réécriture ; `None` si elle est inutilisable.
fn clean_rewrite(raw: &str) -> Option<String> {
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_matches(|c: char| matches!(c, '"' | '«' | '»' | '`' | '\'')).trim();
    (!line.is_empty() && line.chars().count() <= 400).then(|| line.to_owned())
}

/// Texte de la conversation récente, pour la réécriture.
fn rewrite_prompt(history: &[ChatMessage], question: &str) -> String {
    let clip = |s: &str| -> String { if s.chars().count() > REWRITE_CONTEXT_CHARS { format!("{}…", s.chars().take(REWRITE_CONTEXT_CHARS).collect::<String>()) } else { s.to_owned() } };
    let start = history.len().saturating_sub(REWRITE_CONTEXT_MESSAGES);
    let mut out = String::from("Conversation :
");
    for m in &history[start..] {
        let who = if m.role == forge_core::llm::Role::User { "Utilisateur" } else { "Assistant" };
        out.push_str(&format!("{who} : {}
", clip(&m.content)));
    }
    out.push_str(&format!("
Dernière question : {question}"));
    out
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
        scope: ChatScope<'_>,
        events: &UnboundedSender<ChatEvent>,
    ) -> RagResult<String> {
        match self.chat_inner(agent, llm, history, question, scope, events).await {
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
        scope: ChatScope<'_>,
        events: &UnboundedSender<ChatEvent>,
    ) -> RagResult<String> {
        let kb_ids: Vec<String> =
            self.db.knowledge_bases_for_agent(&agent.id).await?.into_iter().map(|kb| kb.id).collect();
        // Une question de suivi (« et pour la prod ? ») se cherche mal telle quelle : on la réécrit d'abord en question autonome.
        let mut query = question.to_owned();
        if !history.is_empty() {
            let request = [ChatMessage::system(REWRITE_SYSTEM), ChatMessage::user(rewrite_prompt(&history, question))];
            let req = ChatRequest { model: agent.model.clone(), temperature: 0.0, messages: request.to_vec(), tools: vec![] };
            match llm.chat(req).await {
                Ok(resp) => {
                    if let Some(rewritten) = clean_rewrite(&resp.content).filter(|r| r != question) {
                        let _ = events.send(ChatEvent::Rewritten { query: rewritten.clone() });
                        query = rewritten;
                    }
                }
                Err(e) => tracing::warn!(error = %e, "question rewrite failed; using the original question"),
            }
        }
        let hits = self.search_in(&kb_ids, &query, if scope.wide { TOP_K_WIDE } else { TOP_K }, scope.files).await?;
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

#[cfg(test)]
mod tests {
    use super::{clean_rewrite, rewrite_prompt};
    use forge_core::llm::ChatMessage;

    #[test]
    fn rewrite_output_is_cleaned_or_rejected() {
        assert_eq!(clean_rewrite("  \"Comment déployer en production ?\"
(note)"), Some("Comment déployer en production ?".to_owned()));
        assert_eq!(clean_rewrite("« Et la sécurité ? »"), Some("Et la sécurité ?".to_owned()));
        assert_eq!(clean_rewrite("   
  "), None);
        assert_eq!(clean_rewrite(&"x".repeat(500)), None);
    }

    #[test]
    fn rewrite_prompt_keeps_only_recent_messages() {
        let history: Vec<ChatMessage> = (0..10).map(|i| if i % 2 == 0 { ChatMessage::user(format!("q{i}")) } else { ChatMessage::assistant(format!("r{i}"), vec![]) }).collect();
        let p = rewrite_prompt(&history, "et ensuite ?");
        assert!(!p.contains("q0") && p.contains("q4") && p.contains("r9") && p.ends_with("Dernière question : et ensuite ?"));
    }
}
