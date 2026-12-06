//! `agentforge-server` : AgentForge sans interface, pour un serveur ou un conteneur.
//!
//! ```text
//! agentforge-server [--data <dossier>] [--host 127.0.0.1] [--port 8788]
//! ```
//! Le dossier de données contient `agentforge.db` (la base de l'application de bureau, ou une de ses sauvegardes).
//! Les planifications et les déclencheurs des pipelines tournent comme dans l'application ; l'API HTTP lance des
//! pipelines et suit leurs exécutions. Variables : `AGENTFORGE_DATA`, `AGENTFORGE_HOST`, `PORT`, `AGENTFORGE_API_KEY`
//! (exigée dès que le serveur écoute ailleurs que sur cette machine), les clés des modèles (`ANTHROPIC_API_KEY`,
//! `OPENAI_API_KEY`…) et les jetons des connecteurs (`AGENTFORGE_SECRET_<CLÉ>`).

use std::path::PathBuf;
use std::sync::Arc;

use forge_runtime::server::{is_loopback, router, ServerState};
use forge_runtime::{triggers, Runtime};

fn value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

async fn run() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("agentforge-server [--data <dossier>] [--host <adresse>] [--port <n>]");
        println!("  Le dossier de données doit contenir agentforge.db (copie de la base de l'application de bureau).");
        println!("  --host 0.0.0.0 rend le serveur joignable depuis le réseau : AGENTFORGE_API_KEY est alors obligatoire.");
        return Ok(());
    }
    let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let data_dir = value(&args, "--data").or_else(|| env("AGENTFORGE_DATA")).map_or_else(|| PathBuf::from("data"), PathBuf::from);
    let host = value(&args, "--host").or_else(|| env("AGENTFORGE_HOST")).unwrap_or_else(|| "127.0.0.1".into());
    let port = value(&args, "--port").or_else(|| env("PORT")).and_then(|p| p.parse::<u16>().ok()).unwrap_or(8788);
    let api_key = env("AGENTFORGE_API_KEY");
    anyhow::ensure!(
        api_key.is_some() || is_loopback(&host),
        "AGENTFORGE_API_KEY est obligatoire quand le serveur écoute sur {host} : sans clé, n'importe qui sur le réseau pourrait lancer vos pipelines"
    );

    std::fs::create_dir_all(&data_dir).map_err(|e| anyhow::anyhow!("dossier de données inutilisable ({}) : {e}", data_dir.display()))?;
    // Avec une clé maîtresse, les clés des modèles et jetons se saisissent depuis l'interface et sont conservés chiffrés.
    let master_key = env("AGENTFORGE_MASTER_KEY");
    let secrets = match &master_key {
        Some(key) => forge_core::secrets::SecretStore::encrypted(data_dir.join("secrets.enc"), key)?,
        None => forge_core::secrets::SecretStore::new(),
    };
    let runtime = Arc::new(Runtime::init_with(&data_dir, secrets).await?);
    let (agents, pipelines) = runtime.db.content_counts().await?;
    // Espace d'équipe (au moins un compte) : les agents ne lancent plus de commandes directement sur ce serveur,
    // sauf décision explicite de son administrateur.
    let allow_host = env("AGENTFORGE_ALLOW_HOST_COMMANDS").is_some_and(|v| matches!(v.as_str(), "1" | "true" | "oui"));
    let members = runtime.db.user_count().await?;
    if members > 0 && !allow_host {
        forge_core::policy::set_host_commands(false);
    }
    if members > 0 {
        forge_core::policy::set_personal_providers(false);
    }
    triggers::spawn(runtime.db.clone(), runtime.secrets.clone(), runtime.orchestrator.clone());

    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await.map_err(|e| anyhow::anyhow!("impossible d'écouter sur {host}:{port} : {e}"))?;
    println!("AgentForge (mode serveur) est prêt.");
    println!("  Données      : {} — {agents} agent(s), {pipelines} pipeline(s)", data_dir.display());
    if pipelines == 0 {
        println!("  Aucun pipeline : arrêtez le serveur et copiez la base agentforge.db de l'application de bureau dans ce dossier.");
    }
    println!("  API          : http://{host}:{port}/api/health");
    println!("  Secrets      : {}", if master_key.is_some() { "fichier chiffré (AGENTFORGE_MASTER_KEY), saisis depuis l'interface" } else { "variables d'environnement — définissez AGENTFORGE_MASTER_KEY pour les saisir depuis l'interface" });
    println!("  Espace       : {}", if members > 0 { format!("{members} compte(s)") } else if env("AGENTFORGE_SETUP_TOKEN").is_some() { "aucun compte — créez le premier depuis l'interface avec AGENTFORGE_SETUP_TOKEN".to_owned() } else { "aucun compte (définissez AGENTFORGE_SETUP_TOKEN pour ouvrir un espace d'équipe)".to_owned() });
    println!("  API protégée : {}", if api_key.is_some() { "oui (AGENTFORGE_API_KEY)" } else { "non — accessible uniquement depuis cette machine" });
    axum::serve(listener, router(ServerState { setup_token: env("AGENTFORGE_SETUP_TOKEN"), ui_dir: env("AGENTFORGE_UI").map(PathBuf::from).filter(|d| d.join("index.html").is_file()), lock_host_commands: !allow_host, ..ServerState::new(runtime, api_key.clone()) }).into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    if let Err(e) = run().await {
        eprintln!("Erreur : {e}");
        std::process::exit(1);
    }
}
