//! Export d'une application autonome : les agents choisis et leurs bases de connaissance, avec un
//! serveur (chat web, API REST, documentation Swagger) qui tourne sans AgentForge.

use std::path::{Path, PathBuf};

use forge_core::models::LlmProvider;
use serde::Serialize;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

const SERVER: &str = if cfg!(windows) { "agentforge-serve.exe" } else { "agentforge-serve" };
const CONFIG_FILE: &str = "agentforge-app.json";

#[derive(Debug, Serialize)]
pub struct AppExport {
    /// Dossier de l'application exportée.
    pub dir: String,
    pub agents: usize,
    pub knowledge_bases: usize,
    pub files: i64,
    pub chunks: i64,
    pub port: u16,
    /// Ce qu'il faut sur la machine de déploiement (clés, services), en clair pour l'utilisateur.
    pub requirements: Vec<String>,
}

fn invalid(msg: impl Into<String>) -> CommandError {
    CommandError::Invalid(msg.into())
}

/// Nom de dossier sûr dérivé du nom de l'application.
fn slug(name: &str) -> String {
    let s: String = name.trim().chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "application".into() } else { s }
}

/// Le serveur est cherché à côté de l'exécutable d'AgentForge.
fn server_binary() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    Some(dir.join(SERVER)).filter(|p| p.is_file())
}

fn write(path: &Path, content: &str) -> CommandResult<()> {
    std::fs::write(path, content).map_err(|e| invalid(format!("écriture de {} impossible : {e}", path.display())))
}

#[tauri::command]
pub async fn app_export(
    state: State<'_, AppState>,
    name: String,
    description: String,
    agent_ids: Vec<String>,
    dest: String,
    port: u16,
) -> CommandResult<AppExport> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(invalid("donnez un nom à l'application"));
    }
    if agent_ids.is_empty() {
        return Err(invalid("choisissez au moins un agent"));
    }
    if dest.trim().is_empty() {
        return Err(invalid("choisissez un dossier de destination"));
    }
    let server = server_binary().ok_or_else(|| {
        invalid(format!("le serveur « {SERVER} » est introuvable à côté d'AgentForge. Construisez-le avec : cargo build --release -p forge-serve"))
    })?;

    let dir = PathBuf::from(dest.trim()).join(slug(&name));
    // On ne réécrit que dans un dossier vide ou dans un export précédent.
    if dir.is_dir() && !dir.join(CONFIG_FILE).is_file() && std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some()) {
        return Err(invalid(format!("le dossier {} existe et n'est pas un export AgentForge : choisissez-en un autre", dir.display())));
    }
    let data = dir.join("data");
    std::fs::create_dir_all(&data).map_err(|e| invalid(format!("création de {} impossible : {e}", data.display())))?;
    let db_path = data.join("agentforge.db");
    for suffix in ["", "-wal", "-shm"] {
        let old = data.join(format!("agentforge.db{suffix}"));
        if old.is_file() {
            std::fs::remove_file(&old).map_err(|e| invalid(format!("remplacement de {} impossible (l'application exportée est-elle en cours d'exécution ?) : {e}", old.display())))?;
        }
    }

    let src_path = state.default_workspace.parent().map(|p| p.join("agentforge.db")).ok_or_else(|| invalid("dossier de données introuvable"))?;
    let stats = forge_rag::export::export_database(&state.db, &src_path, &db_path, &agent_ids).await?;

    std::fs::copy(&server, dir.join(SERVER)).map_err(|e| invalid(format!("copie du serveur impossible : {e}")))?;

    // Ce dont la machine de déploiement aura besoin.
    let mut requirements: Vec<String> = Vec::new();
    let mut need = |line: String| {
        if !requirements.contains(&line) {
            requirements.push(line);
        }
    };
    for id in &agent_ids {
        let agent = state.db.get_agent(id).await?;
        match agent.provider {
            LlmProvider::Anthropic => need("Variable d'environnement ANTHROPIC_API_KEY (clé Anthropic)".into()),
            LlmProvider::OpenAi => need("Variable d'environnement OPENAI_API_KEY (clé OpenAI)".into()),
            LlmProvider::Gemini => need("Variable d'environnement GEMINI_API_KEY (clé Google Gemini)".into()),
            LlmProvider::Ollama => need(format!("Ollama en marche, avec le modèle « {} »", agent.model)),
            LlmProvider::ClaudeCode => need("CLI Claude Code installé et connecté (abonnement)".into()),
        }
        for kb in state.db.knowledge_bases_for_agent(id).await? {
            match kb.embedding_model.split_once(':') {
                Some(("openai", _)) => need("Variable d'environnement OPENAI_API_KEY (embeddings des questions)".into()),
                Some(("ollama", model)) => need(format!("Ollama en marche, avec le modèle d'embedding « {model} »")),
                _ => {}
            }
        }
    }
    drop(need);

    let config = serde_json::json!({ "name": name, "description": description.trim(), "default_agent": agent_ids.first(), "port": port });
    write(&dir.join(CONFIG_FILE), &serde_json::to_string_pretty(&config).unwrap_or_default())?;

    write(
        &dir.join("start.bat"),
        &format!(
            "@echo off\r\nrem Lance l'application et ouvre le chat dans le navigateur.\r\ncd /d \"%~dp0\"\r\nif exist \"cles.bat\" call \"cles.bat\"\r\nstart \"\" /b cmd /c \"timeout /t 2 /nobreak >nul & start http://localhost:{port}/\"\r\nagentforge-serve.exe --port {port}\r\npause\r\n"
        ),
    )?;
    write(
        &dir.join("start.sh"),
        &format!("#!/bin/sh\n# Lance l'application (binaire Linux/macOS à construire : cargo build --release -p forge-serve).\ncd \"$(dirname \"$0\")\"\n[ -f ./cles.sh ] && . ./cles.sh\nexec ./agentforge-serve --port {port} \"$@\"\n"),
    )?;
    write(
        &dir.join("cles.exemple.bat"),
        "@echo off\r\nrem Copiez ce fichier en « cles.bat » et renseignez vos clés : start.bat le charge au démarrage.\r\nrem set ANTHROPIC_API_KEY=...\r\nrem set OPENAI_API_KEY=...\r\nrem Protège l'API (obligatoire si le serveur est joignable depuis le réseau) :\r\nrem set AGENTFORGE_API_KEY=une-longue-chaine-secrete\r\n",
    )?;
    let needs = if requirements.is_empty() { "- Rien de plus : cette application fonctionne hors ligne.\n".to_owned() } else { requirements.iter().map(|r| format!("- {r}\n")).collect::<String>() };
    write(
        &dir.join("LISEZMOI.md"),
        &format!(
            "# {name}\n\n{intro}Application autonome exportée par AgentForge : {agents} agent(s), {kbs} base(s) de connaissance, {files} fichier(s), {chunks} extrait(s) indexé(s).\n\n\
             ## Démarrer\n\n\
             Sous Windows, double-cliquez sur `start.bat` : le serveur démarre et le chat s'ouvre dans le navigateur.\n\n\
             | Adresse | Contenu |\n|---|---|\n\
             | http://localhost:{port}/ | Chat avec les agents |\n\
             | http://localhost:{port}/docs | Documentation interactive de l'API (Swagger) |\n\
             | http://localhost:{port}/openapi.json | Description OpenAPI 3 |\n\n\
             ## Ce qu'il faut sur la machine\n\n{needs}\n\
             Les clés ne sont jamais copiées dans ce dossier. Sur le poste où AgentForge est installé, celles de son trousseau sont réutilisées ; ailleurs, copiez `cles.exemple.bat` en `cles.bat` et renseignez-les.\n\n\
             ## Exposer l'application à d'autres machines\n\n\
             Par défaut le serveur n'écoute que sur cette machine. Pour l'ouvrir au réseau :\n\n\
             ```\nset AGENTFORGE_API_KEY=une-longue-chaine-secrete\nagentforge-serve.exe --host 0.0.0.0 --port {port}\n```\n\n\
             Avec `AGENTFORGE_API_KEY`, chaque appel à l'API doit porter l'en-tête `X-API-Key` (ou `Authorization: Bearer`). `AGENTFORGE_CORS_ORIGIN` autorise les appels depuis une page web d'une autre origine.\n\n\
             ## Exemple d'appel\n\n\
             ```\ncurl -X POST http://localhost:{port}/api/chat -H \"Content-Type: application/json\" -d \"{{\\\"question\\\": \\\"Votre question\\\"}}\"\n```\n\n\
             ## Contenu du dossier\n\n\
             - `{SERVER}` : le serveur (chat, API, documentation, tout est embarqué).\n\
             - `data/agentforge.db` : les agents et leurs bases de connaissance indexées. Rien d'autre n'a été copié (ni réglages, ni historique).\n\
             - `agentforge-app.json` : nom, port et agent par défaut.\n\n\
             Mettre à jour une base après modification des documents : `POST /api/knowledge/{{id}}/index` (la source doit être accessible depuis cette machine).\n",
            intro = if description.trim().is_empty() { String::new() } else { format!("{}\n\n", description.trim()) },
            agents = stats.agents,
            kbs = stats.knowledge_bases,
            files = stats.files,
            chunks = stats.chunks,
        ),
    )?;

    Ok(AppExport { dir: dir.display().to_string(), agents: stats.agents, knowledge_bases: stats.knowledge_bases, files: stats.files, chunks: stats.chunks, port, requirements })
}

/// Démarre l'application exportée sur ce poste (fenêtre de console à part).
#[tauri::command]
pub async fn app_export_start(dir: String) -> CommandResult<()> {
    let dir = PathBuf::from(dir);
    if !dir.join(CONFIG_FILE).is_file() {
        return Err(invalid("ce dossier n'est pas une application exportée"));
    }
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", "start.bat"]);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.arg("start.sh");
        c
    };
    cmd.current_dir(&dir).spawn().map_err(|e| invalid(format!("démarrage impossible : {e}")))?;
    Ok(())
}
