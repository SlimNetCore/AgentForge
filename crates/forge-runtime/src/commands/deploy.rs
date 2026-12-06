//! Export d'une application autonome : les agents choisis et leurs bases de connaissance, avec un
//! serveur (chat web, API REST, documentation Swagger) qui tourne sans AgentForge.

use std::path::{Path, PathBuf};

use forge_core::models::LlmProvider;
use serde::Serialize;

use crate::commands::error::{CommandError, CommandResult};
use crate::Runtime;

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
    /// Clé publique du widget (aussi dans `agentforge-app.json`).
    pub widget_key: String,
    /// Origines autorisées à intégrer le chat.
    pub widget_origins: Vec<String>,
    /// Balise à coller dans la page d'une application existante.
    pub script_snippet: String,
    /// Iframe équivalente.
    pub iframe_snippet: String,
}

/// Réglages d'intégration saisis à l'export.
#[derive(Debug, Default, serde::Deserialize)]
pub struct WidgetOptions {
    /// Origines (`https://intranet.exemple.fr`) autorisées à intégrer le chat.
    #[serde(default)]
    pub origins: Vec<String>,
    #[serde(default)]
    pub title: String,
    /// Couleur d'accent CSS.
    #[serde(default)]
    pub accent: String,
}

/// Origine propre (`https://hôte[:port]`) ou `None` : pas de chemin, de joker ni de caractère de contrôle.
fn clean_origin(raw: &str) -> Option<String> {
    let o = raw.trim().trim_end_matches('/');
    let rest = o.strip_prefix("https://").or_else(|| o.strip_prefix("http://"))?;
    let ok = !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
    ok.then(|| o.to_owned())
}

/// Clé aléatoire de 64 caractères hexadécimaux.
fn random_key() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

fn snippets(base: &str, key: &str, title: &str) -> (String, String) {
    let title_attr = if title.is_empty() { String::new() } else { format!(" data-title=\"{}\"", title.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")) };
    (
        format!("<script src=\"{base}/widget.js\" data-key=\"{key}\"{title_attr} defer></script>"),
        format!("<iframe src=\"{base}/embed#k={key}\" title=\"Assistant\" style=\"width:100%;height:640px;border:0;border-radius:12px\" allow=\"clipboard-write\"></iframe>"),
    )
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

pub async fn app_export(
    state: &Runtime,
    name: String,
    description: String,
    agent_ids: Vec<String>,
    dest: String,
    port: u16,
    widget: Option<WidgetOptions>,
) -> CommandResult<AppExport> {
    let widget = widget.unwrap_or_default();
    let mut origins: Vec<String> = Vec::new();
    for raw in widget.origins.iter().filter(|o| !o.trim().is_empty()) {
        let o = clean_origin(raw).ok_or_else(|| invalid(format!("origine invalide : « {} » (attendu : https://hote[:port], sans chemin)", raw.trim())))?;
        if !origins.contains(&o) {
            origins.push(o);
        }
    }
    let title = widget.title.trim().chars().take(60).collect::<String>();
    let accent = widget.accent.trim().to_owned();
    if !accent.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '#' | '(' | ')' | ',' | '.' | '%' | ' ')) {
        return Err(invalid("couleur d'accent invalide (exemple : #2f5fd0)"));
    }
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

    let widget_key = random_key();
    let config = serde_json::json!({
        "name": name,
        "description": description.trim(),
        "default_agent": agent_ids.first(),
        "port": port,
        "widget": { "key": widget_key, "origins": origins, "title": title, "accent": accent, "greeting": "", "position": "right" },
    });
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
    let base = format!("http://localhost:{port}");
    let (script_snippet, iframe_snippet) = snippets(&base, &widget_key, &title);
    write(&dir.join("integration.html"), &integration_page(&name, &base, &script_snippet, &iframe_snippet, &origins))?;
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
             ## Intégrer le chat dans une application existante\n\n\
             Ouvrez `integration.html` : il contient la balise `<script>` (bulle de chat flottante) et l'`<iframe>` à coller dans vos pages. Remplacez `http://localhost:{port}` par l'adresse publique du serveur.\n\n\
             - La **clé de widget** (dans `agentforge-app.json`, bloc `widget`) n'ouvre que le chat : jamais la réindexation ni la recherche brute.\n\
             - **Origines autorisées** : {origins_text}. Seules ces pages peuvent intégrer le chat ou appeler l'API depuis un navigateur ; ajoutez-en dans `widget.origins`.\n\
             - Pour que la clé soit exigée, définissez `AGENTFORGE_API_KEY` : sans elle, l'API reste ouverte à qui peut joindre le serveur.\n\n\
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
            origins_text = if origins.is_empty() { "aucune pour l'instant (le chat n'est utilisable que sur le serveur lui-même)".to_owned() } else { origins.join(", ") },
        ),
    )?;

    Ok(AppExport { dir: dir.display().to_string(), agents: stats.agents, knowledge_bases: stats.knowledge_bases, files: stats.files, chunks: stats.chunks, port, requirements, widget_key, widget_origins: origins, script_snippet, iframe_snippet })
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Page d'aide à l'intégration : les deux snippets et les origines autorisées.
fn integration_page(name: &str, base: &str, script: &str, iframe: &str, origins: &[String]) -> String {
    let origins_html = if origins.is_empty() { "<p><em>Aucune origine déclarée : ajoutez celles de vos applications dans <code>agentforge-app.json</code> (<code>widget.origins</code>).</em></p>".to_owned() } else { format!("<ul>{}</ul>", origins.iter().map(|o| format!("<li><code>{}</code></li>", html_escape(o))).collect::<String>()) };
    format!(
        "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\"><title>Intégrer {n}</title><style>body{{font:15px/1.6 system-ui,sans-serif;max-width:50rem;margin:2rem auto;padding:0 1rem;color:#171a21}}pre{{background:#f0f2f6;padding:12px;border-radius:8px;overflow:auto;white-space:pre-wrap}}code{{background:#f0f2f6;padding:1px 4px;border-radius:4px}}</style></head><body>\
         <h1>Intégrer « {n} »</h1><p>Adresse du serveur dans ces exemples : <code>{b}</code>. Remplacez-la par l'adresse publique de votre serveur.</p>\
         <h2>1. Bulle de chat (script)</h2><p>À coller avant <code>&lt;/body&gt;</code> dans la page :</p><pre>{s}</pre>\
         <h2>2. Dans une page (iframe)</h2><pre>{i}</pre>\
         <h2>Origines autorisées</h2>{o}<p>Ces pages seules peuvent afficher le chat. La clé du widget n'ouvre que le chat.</p></body></html>",
        n = html_escape(name),
        b = html_escape(base),
        s = html_escape(script),
        i = html_escape(iframe),
        o = origins_html,
    )
}

/// Démarre l'application exportée sur ce poste (fenêtre de console à part).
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn origins_are_cleaned_and_unsafe_ones_refused() {
        assert_eq!(clean_origin(" https://intranet.exemple.fr/ ").as_deref(), Some("https://intranet.exemple.fr"));
        assert_eq!(clean_origin("http://localhost:3000").as_deref(), Some("http://localhost:3000"));
        for bad in ["*", "intranet.exemple.fr", "https://a.fr/chemin", "https://a.fr; script-src *", "javascript:alert(1)", "https://"] {
            assert!(clean_origin(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn keys_are_long_and_unique_and_snippets_carry_them() {
        let (a, b) = (random_key(), random_key());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        let (script, iframe) = snippets("http://localhost:8787", &a, "Aide \"RH\"");
        assert!(script.contains(&format!("src=\"http://localhost:8787/widget.js\" data-key=\"{a}\"")));
        assert!(script.contains("data-title=\"Aide &quot;RH&quot;\""));
        assert!(iframe.contains(&format!("http://localhost:8787/embed#k={a}")));
    }

    #[test]
    fn integration_page_escapes_its_inputs() {
        let page = integration_page("<b>Démo</b>", "http://localhost:1", "<script src=\"x\"></script>", "<iframe></iframe>", &["https://a.fr".into()]);
        assert!(!page.contains("<b>Démo</b>") && page.contains("&lt;b&gt;Démo"));
        assert!(page.contains("&lt;script src=") && page.contains("https://a.fr"));
    }
}
