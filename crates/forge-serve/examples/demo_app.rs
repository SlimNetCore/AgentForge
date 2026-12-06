//! Fabrique une petite application exportée de démonstration (sans réseau : embedder `hash`).
//! `cargo run -p forge-serve --example demo_app -- <dossier>` puis
//! `agentforge-serve --data <dossier>/data`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use forge_core::models::{Agent, KnowledgeScope, LlmProvider};
use forge_core::secrets::SecretStore;
use forge_db::Db;
use forge_rag::{KbSource, RagEngine};

#[tokio::main]
async fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("dossier de destination"));
    let work = dir.join("source");
    let docs = work.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(docs.join("contrat.md"), "# Contrat de maintenance\n\nLa résiliation demande un préavis de trois mois, par lettre recommandée.\n\n## Tarifs\n\nLa redevance annuelle est révisée chaque premier janvier.\n").unwrap();
    std::fs::write(docs.join("support.md"), "# Support\n\nLe support répond du lundi au vendredi, de 9 h à 18 h. Les incidents critiques sont pris en charge sous quatre heures.\n").unwrap();

    let src_path = work.join("src.db");
    let db = Db::open(&src_path).await.unwrap();
    let now = chrono::Utc::now();
    let agent = db
        .create_agent(&Agent { version: 1,
            id: String::new(),
            name: "Juriste".into(),
            role: "Expert contrats".into(),
            system_prompt: "Tu réponds précisément, en français.".into(),
            provider: LlmProvider::Ollama,
            model: "llama3.2".into(),
            temperature: 0.2,
            max_iterations: 5,
            pos_x: 0.0,
            pos_y: 0.0,
            created_at: now,
            updated_at: now,
        })
        .await
        .unwrap();
    let engine = RagEngine::new(db.clone(), SecretStore::new());
    let kb = engine.create_knowledge_base("Contrats", KnowledgeScope::Team, None, &KbSource::Folder { path: docs.display().to_string() }, "hash:256").await.unwrap();
    db.set_kb_agents(&kb.id, std::slice::from_ref(&agent.id)).await.unwrap();
    engine.index(&kb.id).await.unwrap();

    let dest = dir.join("data").join("agentforge.db");
    let _ = std::fs::remove_file(&dest);
    let stats = forge_rag::export::export_database(&db, &src_path, &dest, std::slice::from_ref(&agent.id)).await.unwrap();
    std::fs::write(
        dir.join(forge_serve::CONFIG_FILE),
        serde_json::json!({ "name": "Assistant contrats", "description": "Démonstration : un agent et sa base documentaire.", "default_agent": agent.id, "port": 8791 }).to_string(),
    )
    .unwrap();
    println!("application de démonstration : {} ({} fichiers, {} extraits)", dir.display(), stats.files, stats.chunks);
}
