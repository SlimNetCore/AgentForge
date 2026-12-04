#![allow(clippy::unwrap_used, clippy::expect_used)]

use async_trait::async_trait;
use chrono::Utc;
use forge_core::llm::{ChatRequest, ChatResponse, LlmClient};
use forge_core::models::*;
use forge_core::secrets::SecretStore;
use forge_core::CoreResult;
use forge_db::Db;
use forge_rag::{ChatEvent, KbSource, RagEngine};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

/// LLM qui renvoie sa réponse en deux fragments et capture le prompt système reçu.
struct Streaming(std::sync::Mutex<String>);
#[async_trait]
impl LlmClient for Streaming {
    async fn chat(&self, _: ChatRequest) -> CoreResult<ChatResponse> {
        unreachable!("chat_stream is overridden")
    }
    async fn chat_stream(&self, req: ChatRequest, tx: &UnboundedSender<String>) -> CoreResult<ChatResponse> {
        *self.0.lock().unwrap() = req.messages[0].content.clone();
        let _ = tx.send("Voir ".into());
        let _ = tx.send("[1].".into());
        Ok(ChatResponse { content: "Voir [1].".into(), tool_calls: vec![] })
    }
}

fn write(dir: &std::path::Path, rel: &str, content: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

async fn agent(db: &Db) -> Agent {
    db.create_agent(&Agent {
        id: String::new(), name: "doc".into(), role: "Expert".into(), system_prompt: String::new(),
        provider: LlmProvider::Ollama, model: "m".into(), temperature: 0.0, max_iterations: 5,
        pos_x: 0.0, pos_y: 0.0, created_at: Utc::now(), updated_at: Utc::now(),
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn index_search_incremental_and_chat_with_citations() {
    let docs = tempfile::tempdir().unwrap();
    write(docs.path(), "docs/deploiement.md", "# Déploiement\nPour déployer, lancer la commande kubectl apply sur le cluster production.\n");
    write(docs.path(), "docs/auth.md", "# Authentification\nLes jetons JWT expirent après une heure et sont renouvelés via le refresh token.\n");
    write(docs.path(), "src/billing.rs", "/// Calcule la facture mensuelle\nfn compute_invoice(total: u64) -> u64 {\n    total * 12\n}\n");

    let db = Db::open_in_memory().await.unwrap();
    let engine = RagEngine::new(db.clone(), SecretStore::new());
    let agent = agent(&db).await;
    let source = KbSource::Folder { path: docs.path().to_string_lossy().into_owned() };
    let kb = engine
        .create_knowledge_base("docs", KnowledgeScope::Agent, Some(agent.id.clone()), &source, "hash:512")
        .await
        .unwrap();
    assert_eq!(kb.dimension, 512);

    let r1 = engine.index(&kb.id).await.unwrap();
    assert_eq!((r1.files_indexed, r1.files_unchanged), (3, 0));

    // Recherche sémantique (lexicale ici) : le bon fichier arrive en tête.
    let hits = engine.search(std::slice::from_ref(&kb.id), "expiration des jetons JWT et refresh token", 3).await.unwrap();
    assert_eq!(hits[0].path, "docs/auth.md");
    assert_eq!((hits[0].start_line, hits[0].end_line), (1, 2));

    // Incrémental : rien ne change -> rien n'est ré-indexé.
    let r2 = engine.index(&kb.id).await.unwrap();
    assert_eq!((r2.files_indexed, r2.files_unchanged), (0, 3));
    // Un fichier modifié + un fichier supprimé.
    write(docs.path(), "docs/auth.md", "# Authentification\nLes sessions utilisent désormais des cookies signés.\n");
    std::fs::remove_file(docs.path().join("src/billing.rs")).unwrap();
    let r3 = engine.index(&kb.id).await.unwrap();
    assert_eq!((r3.files_indexed, r3.files_unchanged, r3.files_removed), (1, 1, 1));
    let hits = engine.search(std::slice::from_ref(&kb.id), "cookies signés sessions", 1).await.unwrap();
    assert_eq!(hits[0].path, "docs/auth.md");
    assert!(hits[0].content.contains("cookies"));
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chunks").fetch_one(db.pool()).await.unwrap();
    assert_eq!(total, 2, "removed/old chunks must be purged");

    // Chat : sources d'abord, puis deltas, puis Done ; le prompt contient les extraits numérotés.
    let llm = Streaming(Default::default());
    let (tx, mut rx) = unbounded_channel();
    let answer = engine.chat_stream(&agent, &llm, vec![], "Comment déployer en production ?", &tx).await.unwrap();
    drop(tx);
    assert_eq!(answer, "Voir [1].");
    let mut events = Vec::new();
    while let Some(e) = rx.recv().await {
        events.push(e);
    }
    let ChatEvent::Sources { citations } = &events[0] else { panic!("first event must be Sources: {events:?}") };
    assert_eq!(citations[0].path, "docs/deploiement.md");
    assert!(matches!(events[1], ChatEvent::Delta { .. }) && matches!(events[2], ChatEvent::Delta { .. }));
    assert!(matches!(events.last(), Some(ChatEvent::Done {})));
    let prompt = llm.0.lock().unwrap().clone();
    assert!(prompt.contains("[1] docs/deploiement.md") && prompt.contains("kubectl apply"));

    // Suppression : plus de table vectorielle ni de chunks.
    engine.delete_knowledge_base(&kb.id).await.unwrap();
    assert!(engine.search(std::slice::from_ref(&kb.id), "x", 1).await.is_err());
}

#[tokio::test]
async fn team_knowledge_is_visible_to_pipeline_members() {
    let db = Db::open_in_memory().await.unwrap();
    let engine = RagEngine::new(db.clone(), SecretStore::new());
    let (member, outsider) = (agent(&db).await, agent(&db).await);
    let pipeline = db
        .create_pipeline(&Pipeline {
            id: String::new(), name: "equipe".into(), description: String::new(), enabled: true,
            trigger: serde_json::json!({}), created_at: Utc::now(),
        })
        .await
        .unwrap();
    db.add_pipeline_agent(&pipeline.id, &member.id).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = KbSource::Folder { path: dir.path().to_string_lossy().into_owned() };
    engine
        .create_knowledge_base("equipe-kb", KnowledgeScope::Team, Some(pipeline.id.clone()), &source, "hash:64")
        .await
        .unwrap();
    assert_eq!(db.knowledge_bases_for_agent(&member.id).await.unwrap().len(), 1);
    assert!(db.knowledge_bases_for_agent(&outsider.id).await.unwrap().is_empty());
}
