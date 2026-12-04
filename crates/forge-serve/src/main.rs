//! `agentforge-serve` : lance l'application exportée (chat web, API, documentation).
//!
//! ```text
//! agentforge-serve [--port 8787] [--host 127.0.0.1] [--data <dossier>]
//! ```
//! Sans option, le dossier de l'exécutable est celui de l'application : `agentforge-app.json`
//! et `data/agentforge.db` y sont lus. Variables : `PORT`, `AGENTFORGE_HOST`, `AGENTFORGE_API_KEY`
//! (protège l'API), `AGENTFORGE_CORS_ORIGIN`, et les clés des modèles (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`).

use std::path::PathBuf;

fn value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into())).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("agentforge-serve [--port <n>] [--host <adresse>] [--data <dossier>]");
        println!("  --host 0.0.0.0 rend le serveur joignable depuis le réseau : définissez alors AGENTFORGE_API_KEY.");
        return;
    }
    let app_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("."));
    let data_dir = value(&args, "--data").or_else(|| std::env::var("AGENTFORGE_DATA").ok()).map_or_else(|| app_dir.join("data"), PathBuf::from);
    let host = value(&args, "--host").or_else(|| std::env::var("AGENTFORGE_HOST").ok()).unwrap_or_else(|| "127.0.0.1".into());
    let port = value(&args, "--port").or_else(|| std::env::var("PORT").ok()).and_then(|p| p.parse::<u16>().ok());

    if let Err(e) = forge_serve::serve(&app_dir, &data_dir, &host, port).await {
        eprintln!("Erreur : {e}");
        std::process::exit(1);
    }
}
