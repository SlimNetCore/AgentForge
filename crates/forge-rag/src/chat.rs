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
    /// Bases choisies pour cette question (vide = toutes celles de l'agent). Jamais plus larges que l'accès de l'agent.
    pub kbs: &'a [String],
    /// Re-classe les extraits avec le modèle (une requête de plus) : meilleure précision, un peu plus lent.
    pub rerank: bool,
}

/// Bases réellement interrogées : celles de l'agent, réduites aux bases choisies si l'on en a choisi. Un identifiant
/// que l'agent ne peut pas interroger est ignoré ; il n'élargit jamais l'accès.
pub fn effective_kbs(accessible: &[String], wanted: &[String]) -> Vec<String> {
    if wanted.is_empty() {
        return accessible.to_vec();
    }
    accessible.iter().filter(|id| wanted.contains(id)).cloned().collect()
}

/// Deux extraits de la même base et du même fichier dont les lignes se suivent sans trou ni partage.
fn touches(a: &Hit, b: &Hit) -> bool {
    a.kb_id == b.kb_id && a.path == b.path && (a.end_line + 1 == b.start_line || b.end_line + 1 == a.start_line)
}

/// Un seul extrait continu à partir de deux qui se touchent : les lignes communes ne sont pas répétées.
fn join(a: &Hit, b: &Hit) -> Hit {
    let (first, second) = if a.start_line < b.start_line { (a, b) } else { (b, a) };
    let content = format!("{}
{}", first.content, second.content);
    Hit { kb_id: a.kb_id.clone(), path: a.path.clone(), start_line: first.start_line, end_line: second.end_line, content, distance: a.distance.min(b.distance) }
}

/// Fusionne les extraits d'un même fichier (et d'une même base) dont les lignes se touchent ou se chevauchent : le
/// modèle lit un passage continu au lieu de morceaux répétés. L'ordre de pertinence est conservé (un extrait fusionné
/// prend la place de son meilleur membre) et la meilleure distance est gardée.
pub fn merge_hits(hits: Vec<Hit>) -> Vec<Hit> {
    let mut out: Vec<Hit> = Vec::new();
    for h in hits {
        let mut current = h;
        let mut slot: Option<usize> = None;
        // Un extrait fusionné peut à son tour toucher un autre déjà gardé : on recommence jusqu'à stabilité.
        while let Some(pos) = out.iter().position(|o| touches(o, &current)) {
            let other = out.remove(pos);
            current = join(&other, &current);
            slot = Some(slot.map_or(pos, |s| s.min(pos)));
        }
        match slot {
            Some(p) => out.insert(p.min(out.len()), current),
            None => out.push(current),
        }
    }
    out
}

/// Scores de pertinence (0 à 10) lus dans la réponse du modèle : un tableau JSON, ou une ligne par extrait
/// (`1: 7`, `[2] 4`, `3) 9`). `None` si la réponse est inutilisable (mauvais nombre, hors bornes, texte libre).
pub fn parse_scores(raw: &str, n: usize) -> Option<Vec<u8>> {
    let trimmed = raw.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    let valid = |v: Vec<u8>| (v.len() == n && v.iter().all(|s| *s <= 10)).then_some(v);
    if let Ok(values) = serde_json::from_str::<Vec<i64>>(trimmed) {
        return valid(values.into_iter().map(|v| u8::try_from(v).unwrap_or(u8::MAX)).collect());
    }
    let mut scores: Vec<Option<u8>> = vec![None; n];
    for line in trimmed.lines() {
        let digits = |t: &str| -> (Option<usize>, String) {
            let num: String = t.chars().take_while(char::is_ascii_digit).collect();
            (num.parse().ok(), t[num.len()..].to_owned())
        };
        let cleaned = line.trim().trim_start_matches(['[', '(']);
        let (index, rest) = digits(cleaned);
        let rest = rest.trim_start_matches([']', ')', ':', '.', '-', '=', ' ']).to_owned();
        let (score, _) = digits(&rest);
        if let (Some(i), Some(sc)) = (index, score)
            && (1..=n).contains(&i)
        {
            scores[i - 1] = u8::try_from(sc).ok();
        }
    }
    valid(scores.into_iter().collect::<Option<Vec<u8>>>()?)
}

/// Score minimal pour garder un extrait au re-classement.
const RERANK_KEEP: u8 = 3;
const RERANK_SYSTEM: &str = "Tu notes la pertinence d'extraits de documents pour répondre à une question. Réponds uniquement par un tableau JSON d'entiers de 0 (hors sujet) à 10 (répond directement), un par extrait, dans l'ordre. Aucun autre texte.";

/// Re-classe les extraits avec le modèle : écarte ceux qui ne répondent pas à la question, trie les autres du plus au
/// moins pertinent (à égalité, l'ordre d'origine). Tout échec (erreur, délai de 60 s, réponse inutilisable) rend les
/// extraits inchangés : le re-classement ne fait jamais échouer une question.
pub async fn rerank(llm: &dyn LlmClient, model: &str, question: &str, hits: Vec<Hit>) -> Vec<Hit> {
    if hits.len() < 2 {
        return hits;
    }
    let mut prompt = format!("Question : {question}\n\nExtraits :\n");
    for (i, h) in hits.iter().enumerate() {
        prompt.push_str(&format!("[{}] {}\n{}\n\n", i + 1, h.path, h.content.chars().take(500).collect::<String>()));
    }
    let req = ChatRequest { model: model.to_owned(), temperature: 0.0, messages: vec![ChatMessage::system(RERANK_SYSTEM), ChatMessage::user(prompt)], tools: vec![] };
    let Ok(Ok(resp)) = tokio::time::timeout(std::time::Duration::from_secs(60), llm.chat(req)).await else {
        tracing::warn!("rerank failed; keeping the original order");
        return hits;
    };
    let Some(scores) = parse_scores(&resp.content, hits.len()) else {
        tracing::warn!("rerank answer unusable; keeping the original order");
        return hits;
    };
    let mut scored: Vec<(u8, usize, Hit)> = hits.into_iter().enumerate().map(|(i, h)| (scores[i], i, h)).filter(|(sc, _, _)| *sc >= RERANK_KEEP).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, h)| h).collect()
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
        let accessible: Vec<String> = self.db.knowledge_bases_for_agent(&agent.id).await?.into_iter().map(|kb| kb.id).collect();
        let kb_ids = effective_kbs(&accessible, scope.kbs);
        if kb_ids.is_empty() && !scope.kbs.is_empty() {
            // Des bases ont été choisies mais l'agent n'en interroge aucune : réponse franche, sans appeler le modèle.
            let _ = events.send(ChatEvent::Sources { citations: Vec::new() });
            let text = "Aucune des bases choisies n'est interrogeable par cet agent : choisissez-en d'autres.".to_owned();
            let _ = events.send(ChatEvent::Delta { text: text.clone() });
            return Ok(text);
        }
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
        let k = if scope.wide { TOP_K_WIDE } else { TOP_K };
        // Re-classement demandé : on cherche plus large, puis le modèle trie et écarte ; les extraits voisins sont fusionnés.
        let mut hits = merge_hits(self.search_in(&kb_ids, &query, if scope.rerank { k * 2 } else { k }, scope.files).await?);
        if scope.rerank {
            hits = rerank(llm, &agent.model, &query, hits).await;
            hits.truncate(k);
        }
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

    // --- Fusion des extraits voisins et re-classement ---

    use super::{merge_hits, parse_scores, rerank};
    use crate::store::Hit;
    use async_trait::async_trait;
    use forge_core::llm::{ChatRequest, ChatResponse, LlmClient};
    use forge_core::{CoreError, CoreResult};

    fn hit(kb: &str, path: &str, start: i64, end: i64, distance: f64) -> Hit {
        let content = (start..=end).map(|n| format!("l{n}")).collect::<Vec<_>>().join("
");
        Hit { kb_id: kb.into(), path: path.into(), start_line: start, end_line: end, content, distance }
    }

    #[test]
    fn adjacent_hits_of_one_file_are_merged_and_keep_their_line_range() {
        let merged = merge_hits(vec![hit("k", "a.rs", 1, 10, 0.2), hit("k", "a.rs", 11, 15, 0.4), hit("k", "a.rs", 16, 20, 0.5)]);
        assert_eq!(merged.len(), 1);
        let m = &merged[0];
        assert_eq!((m.start_line, m.end_line), (1, 20), "contiguïté stricte (10|11 et 15|16) fusionnée");
        assert_eq!(m.content.lines().count(), 20, "les lignes communes ne sont pas répétées");
        assert!((m.distance - 0.2).abs() < f64::EPSILON, "la meilleure distance est gardée");
        assert!(m.content.starts_with("l1
") && m.content.ends_with("l20"));
    }

    #[test]
    fn hits_sharing_a_line_are_kept_apart_so_no_text_is_lost() {
        // Deux morceaux d'une même ligne très longue : (5,5) et (5,5), ou une frontière en milieu de ligne.
        let merged = merge_hits(vec![hit("k", "a.rs", 5, 5, 0.2), hit("k", "a.rs", 5, 5, 0.3), hit("k", "a.rs", 1, 5, 0.4)]);
        assert_eq!(merged.len(), 3, "une ligne partagée n'est jamais fusionnée : rien n'est jeté");
    }

    #[test]
    fn hits_of_different_files_or_bases_are_never_merged() {
        let hits = vec![hit("k", "a.rs", 1, 10, 0.1), hit("k", "b.rs", 1, 10, 0.2), hit("autre", "a.rs", 1, 10, 0.3), hit("k", "a.rs", 40, 50, 0.4)];
        assert_eq!(merge_hits(hits).len(), 4, "même fichier mais lignes éloignées : séparés aussi");
    }

    #[test]
    fn merging_keeps_the_relevance_order() {
        let merged = merge_hits(vec![hit("k", "b.rs", 1, 5, 0.1), hit("k", "a.rs", 1, 10, 0.2), hit("k", "c.rs", 1, 5, 0.3), hit("k", "a.rs", 11, 12, 0.35)]);
        let order: Vec<&str> = merged.iter().map(|h| h.path.as_str()).collect();
        assert_eq!(order, ["b.rs", "a.rs", "c.rs"], "a.rs garde la place de son meilleur extrait");
    }

    #[test]
    fn scores_are_read_from_json_or_lines_and_bad_input_is_refused() {
        assert_eq!(parse_scores("[8, 2, 10]", 3), Some(vec![8, 2, 10]));
        assert_eq!(parse_scores("```json
[0,5]
```", 2), Some(vec![0, 5]));
        assert_eq!(parse_scores("1: 7
2: 3
3) 9", 3), Some(vec![7, 3, 9]));
        assert_eq!(parse_scores("[1] 4
[2] 6", 2), Some(vec![4, 6]));
        assert_eq!(parse_scores("[8, 2]", 3), None, "mauvais nombre");
        assert_eq!(parse_scores("[8, 20, 1]", 3), None, "hors bornes");
        assert_eq!(parse_scores("je ne sais pas", 2), None);
        assert_eq!(parse_scores("", 1), None);
    }

    struct Fixed(Result<String, String>);
    #[async_trait]
    impl LlmClient for Fixed {
        async fn chat(&self, _: ChatRequest) -> CoreResult<ChatResponse> {
            match &self.0 {
                Ok(text) => Ok(ChatResponse { content: text.clone(), tool_calls: vec![] }),
                Err(e) => Err(CoreError::Llm(e.clone())),
            }
        }
    }

    #[tokio::test]
    async fn a_failing_reranker_keeps_the_original_hits() {
        let hits = vec![hit("k", "a.rs", 1, 5, 0.1), hit("k", "b.rs", 1, 5, 0.2)];
        for llm in [Fixed(Err("panne".into())), Fixed(Ok("n'importe quoi".into())), Fixed(Ok("[1]".into()))] {
            let kept = rerank(&llm, "m", "question", hits.clone()).await;
            assert_eq!(kept.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(), ["a.rs", "b.rs"]);
        }
    }

    #[tokio::test]
    async fn rerank_drops_irrelevant_hits_and_orders_the_rest() {
        let hits = vec![hit("k", "a.rs", 1, 5, 0.1), hit("k", "b.rs", 1, 5, 0.2), hit("k", "c.rs", 1, 5, 0.3), hit("k", "d.rs", 1, 5, 0.4)];
        let kept = rerank(&Fixed(Ok("[2, 9, 3, 9]".into())), "m", "question", hits.clone()).await;
        assert_eq!(kept.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(), ["b.rs", "d.rs", "c.rs"], "score 2 écarté ; à égalité l'ordre d'origine");
        let none = rerank(&Fixed(Ok("[0, 1, 2, 0]".into())), "m", "question", hits).await;
        assert!(none.is_empty(), "rien de pertinent : aucun extrait, la réponse le dira");
    }

    #[test]
    fn chosen_bases_never_widen_what_the_agent_may_query() {
        let mine = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(super::effective_kbs(&mine, &[]), mine, "aucun choix : tout");
        assert_eq!(super::effective_kbs(&mine, &["b".to_owned()]), ["b"]);
        assert_eq!(super::effective_kbs(&mine, &["b".to_owned(), "étrangère".to_owned()]), ["b"], "l'identifiant étranger est ignoré");
        assert!(super::effective_kbs(&mine, &["étrangère".to_owned()]).is_empty());
    }
}
