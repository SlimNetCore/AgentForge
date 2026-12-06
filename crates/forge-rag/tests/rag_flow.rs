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
    db.create_agent(&Agent { version: 1,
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

    // Filtre par fichier : seuls les fichiers choisis sont interrogés, même si un autre correspond mieux.
    let only = ["docs/deploiement.md".to_owned()];
    let hits = engine.search_in(std::slice::from_ref(&kb.id), "expiration des jetons JWT et refresh token", 3, &only).await.unwrap();
    assert!(!hits.is_empty() && hits.iter().all(|h| h.path == "docs/deploiement.md"));
    assert_eq!(engine.list_files(std::slice::from_ref(&kb.id)).await.unwrap(), vec!["docs/auth.md", "docs/deploiement.md", "src/billing.rs"]);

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
    let answer = engine.chat_stream(&agent, &llm, vec![], "Comment déployer en production ?", Default::default(), &tx).await.unwrap();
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
        .create_pipeline(&Pipeline { version: 1,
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

#[tokio::test]
async fn export_keeps_only_the_chosen_agents_and_their_knowledge() {
    let docs = tempfile::tempdir().unwrap();
    write(docs.path(), "contrat.md", "# Contrat\nLa résiliation demande un préavis de trois mois.\n");
    write(docs.path(), "paie.md", "# Paie\nLes salaires sont versés le vingt-huit du mois.\n");
    let other = tempfile::tempdir().unwrap();
    write(other.path(), "secret.md", "# Secret\nDocument d'un agent qui n'est pas exporté.\n");

    let work = tempfile::tempdir().unwrap();
    let src_path = work.path().join("src.db");
    let db = Db::open(&src_path).await.unwrap();
    let engine = RagEngine::new(db.clone(), SecretStore::new());
    let kept = agent(&db).await;
    let left = agent(&db).await;
    let folder = |p: &std::path::Path| KbSource::Folder { path: p.to_string_lossy().into_owned() };

    // Base sans propriétaire, attribuée à l'agent exporté ; base privée d'un autre agent.
    let kb = engine.create_knowledge_base("contrats", KnowledgeScope::Team, None, &folder(docs.path()), "hash:128").await.unwrap();
    db.set_kb_agents(&kb.id, std::slice::from_ref(&kept.id)).await.unwrap();
    let private = engine.create_knowledge_base("privée", KnowledgeScope::Agent, Some(left.id.clone()), &folder(other.path()), "hash:128").await.unwrap();
    engine.index(&kb.id).await.unwrap();
    engine.index(&private.id).await.unwrap();
    db.set_setting("jira", &serde_json::json!({"email": "quelqu.un@exemple.fr"})).await.unwrap();

    let dest_path = work.path().join("export").join("agentforge.db");
    std::fs::create_dir_all(dest_path.parent().unwrap()).unwrap();
    let stats = forge_rag::export::export_database(&db, &src_path, &dest_path, std::slice::from_ref(&kept.id)).await.unwrap();
    assert_eq!((stats.agents, stats.knowledge_bases, stats.files), (1, 1, 2));
    assert!(stats.chunks >= 2);
    // Un seul fichier livré, et refus d'écraser un export existant.
    assert!(!work.path().join("export").join("agentforge.db-wal").exists());
    assert!(forge_rag::export::export_database(&db, &src_path, &dest_path, std::slice::from_ref(&kept.id)).await.is_err());

    let out = Db::open(&dest_path).await.unwrap();
    assert_eq!(out.list_agents().await.unwrap().iter().map(|a| a.id.clone()).collect::<Vec<_>>(), vec![kept.id.clone()]);
    assert_eq!(out.list_knowledge_bases().await.unwrap().len(), 1);
    assert!(out.get_setting("jira").await.unwrap().is_none(), "aucun réglage ne doit être exporté");
    let exported = RagEngine::new(out.clone(), SecretStore::new());
    let kb_ids: Vec<String> = out.knowledge_bases_for_agent(&kept.id).await.unwrap().into_iter().map(|k| k.id).collect();
    assert_eq!(kb_ids, vec![kb.id.clone()]);
    let hits = exported.search(&kb_ids, "préavis de résiliation du contrat", 1).await.unwrap();
    assert_eq!(hits[0].path, "contrat.md");
    // L'index plein texte a suivi la copie, et la base exportée se réindexe sans rien refaire.
    let fts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chunks_fts WHERE chunks_fts MATCH '\"salaires\"'").fetch_one(out.pool()).await.unwrap();
    assert_eq!(fts, 1);
    let again = exported.index(&kb.id).await.unwrap();
    assert_eq!((again.files_indexed, again.files_unchanged), (0, 2));
}

#[tokio::test]
async fn reindex_skips_untouched_files_and_follows_changes() {
    let docs = tempfile::tempdir().unwrap();
    for i in 0..30 {
        write(docs.path(), &format!("d{}/note{i}.md", i % 3), &format!("# Note {i}\nContenu de la note numéro {i} sur le sujet {}.\n", i * 7));
    }
    let db = Db::open_in_memory().await.unwrap();
    let engine = RagEngine::new(db.clone(), SecretStore::new());
    let kb = engine.create_knowledge_base("notes", KnowledgeScope::Team, None, &KbSource::Folder { path: docs.path().to_string_lossy().into_owned() }, "hash:64").await.unwrap();

    let (tx, mut rx) = unbounded_channel();
    let first = engine.index_with(&kb.id, Some(&tx)).await.unwrap();
    drop(tx);
    assert_eq!((first.files_indexed, first.files_unchanged, first.cancelled), (30, 0, false));
    let mut last = None;
    while let Some(p) = rx.recv().await {
        last = Some(p);
    }
    let last = last.unwrap();
    assert_eq!((last.phase.as_str(), last.files_total, last.files_done), ("done", 30, 30));

    let second = engine.index(&kb.id).await.unwrap();
    assert_eq!((second.files_indexed, second.files_unchanged), (0, 30));

    // Un fichier modifié, un supprimé, un ajouté.
    write(docs.path(), "d0/note0.md", "# Note 0\nTexte entièrement réécrit à propos des girafes.\n");
    std::fs::remove_file(docs.path().join("d1/note1.md")).unwrap();
    write(docs.path(), "d2/nouvelle.md", "# Nouvelle\nUne note ajoutée après coup.\n");
    let third = engine.index(&kb.id).await.unwrap();
    assert_eq!((third.files_indexed, third.files_unchanged, third.files_removed), (2, 28, 1));
    let hits = engine.search(std::slice::from_ref(&kb.id), "girafes", 1).await.unwrap();
    assert_eq!(hits[0].path, "d0/note0.md");
    let (files, _) = db.kb_stats(&kb.id).await.unwrap();
    assert_eq!(files, 30);
}

#[tokio::test]
async fn an_exact_sentence_is_found_among_many_unrelated_chunks() {
    let docs = tempfile::tempdir().unwrap();
    // Beaucoup de bruit proche par le vocabulaire, et une seule page contenant la phrase exacte.
    for i in 0..40 {
        write(docs.path(), &format!("bruit/q{i}.md"), &format!("# Question {i}\nLes interfaces Java décrivent des contrats ; les classes C# {i} héritent de méthodes abstraites.\n"));
    }
    write(docs.path(), "rapport.md", "# Question 3\nLes interfaces C# peuvent contenir des méthodes implémentées.\nVrai, mais uniquement depuis C# 8.0\n");

    let db = Db::open_in_memory().await.unwrap();
    let engine = RagEngine::new(db.clone(), SecretStore::new());
    let source = KbSource::Folder { path: docs.path().to_string_lossy().into_owned() };
    let kb = engine.create_knowledge_base("rapport", KnowledgeScope::Team, None, &source, "hash:256").await.unwrap();
    engine.index(&kb.id).await.unwrap();

    let hits = engine.search(std::slice::from_ref(&kb.id), "Les interfaces C# peuvent contenir des méthodes implémentées.", 3).await.unwrap();
    assert_eq!(hits[0].path, "rapport.md");
}
