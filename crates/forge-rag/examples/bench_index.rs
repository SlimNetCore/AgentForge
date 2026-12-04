//! Mesure du débit d'indexation sur un corpus synthétique.
//! `cargo run --release -p forge-rag --example bench_index -- 20000`
//!
//! Crée N petits documents Markdown, les indexe (embedder local `hash:256`, donc sans réseau),
//! puis relance l'indexation sans rien changer, modifie 1 % des fichiers et réindexe, et enfin
//! mesure une recherche.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::cast_precision_loss, clippy::cast_possible_truncation)]

use std::time::Instant;

use forge_core::models::KnowledgeScope;
use forge_core::secrets::SecretStore;
use forge_db::Db;
use forge_rag::{KbSource, RagEngine};

const WORDS: &[&str] = &[
    "agent", "pipeline", "facture", "contrat", "client", "livraison", "serveur", "erreur", "module", "rapport", "analyse", "budget", "projet", "équipe",
    "sécurité", "réseau", "donnée", "modèle", "version", "test", "déploiement", "incident", "ticket", "commande", "stock", "paiement", "document",
];

fn body(i: usize) -> String {
    let mut s = format!("# Document {i}\n\n");
    let mut x = (i as u64).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    for line in 0..12 {
        for _ in 0..14 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            s.push_str(WORDS[(x % WORDS.len() as u64) as usize]);
            s.push(' ');
        }
        s.push_str(if line % 4 == 3 { "\n\n" } else { "\n" });
    }
    s
}

#[tokio::main]
async fn main() {
    let n: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5000);
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "forge_rag=info".into())).with_writer(std::io::stderr).init();
    let root = std::env::temp_dir().join(format!("forge-bench-{}", std::process::id()));
    let corpus = root.join("corpus");
    for i in 0..n {
        let dir = corpus.join(format!("d{:03}", i / 500));
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join(format!("doc{i}.md")), body(i)).expect("write");
    }
    println!("corpus : {n} documents dans {}", corpus.display());

    let db = Db::open(&root.join("bench.db")).await.expect("db");
    let engine = RagEngine::new(db.clone(), SecretStore::new());
    let kb = engine
        .create_knowledge_base("bench", KnowledgeScope::Team, None, &KbSource::Folder { path: corpus.display().to_string() }, "hash:256")
        .await
        .expect("kb");

    let t = Instant::now();
    let r = engine.index(&kb.id).await.expect("index");
    let secs = t.elapsed().as_secs_f64();
    println!("indexation initiale : {:.1} s — {} fichiers, {} extraits — {:.0} fichiers/s", secs, r.files_indexed, r.chunks_added, f64::from(r.files_indexed) / secs);

    let t = Instant::now();
    let r = engine.index(&kb.id).await.expect("reindex");
    println!("réindexation sans changement : {:.2} s ({} inchangés)", t.elapsed().as_secs_f64(), r.files_unchanged);

    for i in (0..n).step_by(100) {
        let dir = corpus.join(format!("d{:03}", i / 500));
        std::fs::write(dir.join(format!("doc{i}.md")), format!("{}\nmise à jour {i}\n", body(i + 7))).expect("write");
    }
    let t = Instant::now();
    let r = engine.index(&kb.id).await.expect("reindex");
    println!("réindexation après 1 % de modifications : {:.2} s ({} modifiés)", t.elapsed().as_secs_f64(), r.files_indexed);

    let t = Instant::now();
    let hits = engine.search(std::slice::from_ref(&kb.id), "incident sécurité réseau paiement", 6).await.expect("search");
    println!("recherche : {:.0} ms ({} résultats, premier : {})", t.elapsed().as_secs_f64() * 1000.0, hits.len(), hits.first().map(|h| h.path.clone()).unwrap_or_default());

    // La base doit être fermée avant de supprimer le dossier (sous Windows, un fichier ouvert ne s'efface pas).
    drop(engine);
    db.pool().close().await;
    if let Err(e) = std::fs::remove_dir_all(&root) {
        eprintln!("nettoyage incomplet de {} : {e}", root.display());
    }
}
