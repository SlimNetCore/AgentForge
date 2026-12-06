#![allow(clippy::unwrap_used, clippy::expect_used)]

use forge_core::models::{Agent, KnowledgeScope, LlmProvider};
use forge_rag::KbSource;
use serde_json::{json, Value};

use super::*;

/// Démarre le serveur sur un port libre, avec un agent et une base indexée (embedder hors ligne).
/// Modèle factice : répond en deux fragments en citant la première source.
struct Scripted;
#[async_trait::async_trait]
impl LlmClient for Scripted {
    async fn chat(&self, _: forge_core::llm::ChatRequest) -> forge_core::CoreResult<forge_core::llm::ChatResponse> {
        // Réécriture de la question de suivi : réponse vide = on garde la question telle quelle.
        Ok(forge_core::llm::ChatResponse { content: String::new(), tool_calls: vec![] })
    }
    async fn chat_stream(&self, _: forge_core::llm::ChatRequest, tx: &tokio::sync::mpsc::UnboundedSender<String>) -> forge_core::CoreResult<forge_core::llm::ChatResponse> {
        let _ = tx.send("Trois mois ".into());
        let _ = tx.send("[1].".into());
        Ok(forge_core::llm::ChatResponse { content: "Trois mois [1].".into(), tool_calls: vec![] })
    }
}

async fn start(api_key: Option<&str>) -> (String, tempfile::TempDir) {
    start_with(api_key, false).await
}

async fn start_with(api_key: Option<&str>, scripted_llm: bool) -> (String, tempfile::TempDir) {
    start_cfg(api_key, scripted_llm, WidgetConfig::default()).await
}

async fn start_cfg(api_key: Option<&str>, scripted_llm: bool, widget: WidgetConfig) -> (String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("contrat.md"), "# Contrat\n\nLa résiliation demande un préavis de trois mois.\n").unwrap();
    std::fs::write(docs.join("facture.md"), "# Facture\n\nLe paiement est dû sous trente jours.\n").unwrap();

    let db = Db::open(&dir.path().join("agentforge.db")).await.unwrap();
    let agent = db
        .create_agent(&Agent { version: 1,
            id: String::new(),
            name: "Juriste".into(),
            role: "Expert contrats".into(),
            system_prompt: String::new(),
            provider: LlmProvider::Ollama,
            model: "aucun".into(),
            temperature: 0.2,
            max_iterations: 5,
            pos_x: 0.0,
            pos_y: 0.0,
            created_at: chrono_now(),
            updated_at: chrono_now(),
        })
        .await
        .unwrap();
    let config = AppConfig { name: "Démo".into(), widget, ..AppConfig::default() };
    let state = if scripted_llm { ServeState::with_llm(db.clone(), config, Arc::new(Scripted)) } else { ServeState::new(db.clone(), config, api_key.map(str::to_owned), None) };
    let kb = state.0.rag.create_knowledge_base("Docs", KnowledgeScope::Team, None, &KbSource::Folder { path: docs.display().to_string() }, "hash:64").await.unwrap();
    db.set_kb_agents(&kb.id, std::slice::from_ref(&agent.id)).await.unwrap();
    state.0.rag.index(&kb.id).await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    (url, dir)
}

fn chrono_now() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}

#[tokio::test]
async fn pages_docs_and_openapi_are_served() {
    let (url, _dir) = start(None).await;
    let http = reqwest::Client::new();

    let chat = http.get(&url).send().await.unwrap().text().await.unwrap();
    assert!(chat.contains("/assets/chat.js"));
    let chat_js = http.get(format!("{url}/assets/chat.js")).send().await.unwrap().text().await.unwrap();
    assert!(chat_js.contains("/api/chat/stream"));
    let docs = http.get(format!("{url}/docs")).send().await.unwrap().text().await.unwrap();
    assert!(docs.contains("SwaggerUIBundle"));
    let js = http.get(format!("{url}/docs/swagger-ui-bundle.js")).send().await.unwrap();
    assert!(js.status().is_success());
    assert!(js.headers()["content-type"].to_str().unwrap().starts_with("application/javascript"));

    let spec: Value = http.get(format!("{url}/openapi.json")).send().await.unwrap().json().await.unwrap();
    assert_eq!(spec["openapi"], "3.0.3");
    for path in ["/api/chat", "/api/chat/stream", "/api/search", "/api/agents", "/api/knowledge", "/api/knowledge/{id}/index", "/api/health", "/api/info", "/api/agents/{id}/files"] {
        assert!(spec["paths"].get(path).is_some(), "chemin absent de la documentation : {path}");
    }
    // Chaque schéma référencé existe.
    let text = spec.to_string();
    for part in text.split("#/components/schemas/").skip(1) {
        let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        assert!(spec["components"]["schemas"].get(&name).is_some(), "schéma manquant : {name}");
    }
}

#[tokio::test]
async fn agents_knowledge_and_search_answer_from_the_embedded_base() {
    let (url, _dir) = start(None).await;
    let http = reqwest::Client::new();

    let health: Value = http.get(format!("{url}/api/health")).send().await.unwrap().json().await.unwrap();
    assert_eq!(health["status"], "ok");

    let agents: Value = http.get(format!("{url}/api/agents")).send().await.unwrap().json().await.unwrap();
    assert_eq!(agents[0]["name"], "Juriste");
    assert_eq!(agents[0]["knowledge_bases"][0]["files"], 2);

    let hits: Value = http.post(format!("{url}/api/search")).json(&json!({ "query": "préavis résiliation contrat", "k": 1 })).send().await.unwrap().json().await.unwrap();
    assert_eq!(hits.as_array().unwrap().len(), 1);
    assert_eq!(hits[0]["path"], "contrat.md");

    // Agent désigné par son nom ; agent inconnu : 404 ; question vide : 400.
    let by_name = http.post(format!("{url}/api/search")).json(&json!({ "agent": "juriste", "query": "paiement" })).send().await.unwrap();
    assert!(by_name.status().is_success());
    let unknown = http.post(format!("{url}/api/search")).json(&json!({ "agent": "personne", "query": "x" })).send().await.unwrap();
    assert_eq!(unknown.status(), 404);
    let empty = http.post(format!("{url}/api/chat")).json(&json!({ "question": "  " })).send().await.unwrap();
    assert_eq!(empty.status(), 400);

    let kbs: Value = http.get(format!("{url}/api/knowledge")).send().await.unwrap().json().await.unwrap();
    let id = kbs[0]["id"].as_str().unwrap();
    let report: Value = http.post(format!("{url}/api/knowledge/{id}/index")).send().await.unwrap().json().await.unwrap();
    assert_eq!(report["files_unchanged"], 2);
    assert_eq!(report["files_indexed"], 0);
}

#[tokio::test]
async fn api_key_protects_the_api_but_not_health_or_docs() {
    let (url, _dir) = start(Some("secret-de-test")).await;
    let http = reqwest::Client::new();

    assert_eq!(http.get(format!("{url}/api/agents")).send().await.unwrap().status(), 401);
    assert_eq!(http.get(format!("{url}/api/agents")).header("X-API-Key", "mauvaise").send().await.unwrap().status(), 401);
    assert!(http.get(format!("{url}/api/agents")).header("X-API-Key", "secret-de-test").send().await.unwrap().status().is_success());
    assert!(http.get(format!("{url}/api/agents")).bearer_auth("secret-de-test").send().await.unwrap().status().is_success());
    assert!(http.get(format!("{url}/api/health")).send().await.unwrap().status().is_success());
    assert!(http.get(format!("{url}/docs")).send().await.unwrap().status().is_success());

    let spec: Value = http.get(format!("{url}/openapi.json")).send().await.unwrap().json().await.unwrap();
    assert_eq!(spec["security"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn chat_answers_with_citations_and_streams_as_server_sent_events() {
    let (url, _dir) = start_with(None, true).await;
    let http = reqwest::Client::new();
    let body = json!({ "question": "Quel préavis pour la résiliation du contrat ?", "history": [{ "role": "user", "content": "Bonjour" }, { "role": "assistant", "content": "Bonjour." }] });

    let reply: Value = http.post(format!("{url}/api/chat")).json(&body).send().await.unwrap().json().await.unwrap();
    assert_eq!(reply["answer"], "Trois mois [1].");
    assert_eq!(reply["agent"], "Juriste");
    assert_eq!(reply["citations"][0]["index"], 1);
    assert!(reply["citations"].as_array().unwrap().iter().any(|c| c["path"] == "contrat.md"));

    let res = http.post(format!("{url}/api/chat/stream")).json(&body).send().await.unwrap();
    assert!(res.headers()["content-type"].to_str().unwrap().starts_with("text/event-stream"));
    let text = res.text().await.unwrap();
    let events: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("event: ")).collect();
    assert_eq!(events, vec!["sources", "delta", "delta", "done"]);
    let deltas: String = text
        .lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .filter_map(|d| serde_json::from_str::<Value>(d).ok())
        .filter(|v| v["type"] == "delta")
        .map(|v| v["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(deltas, "Trois mois [1].");
}

fn widget_config() -> WidgetConfig {
    WidgetConfig { key: Some("cle-widget-de-test".into()), origins: vec!["https://intranet.exemple.fr/".into()], title: "Aide".into(), accent: "#123456".into(), ..WidgetConfig::default() }
}

#[tokio::test]
async fn widget_key_opens_only_the_chat_and_only_from_declared_origins() {
    let (url, _dir) = start_cfg(Some("admin-secret"), false, widget_config()).await;
    let http = reqwest::Client::new();
    let wk = |req: reqwest::RequestBuilder| req.header("X-Widget-Key", "cle-widget-de-test");

    // Sans clé ou avec une mauvaise clé : 401.
    assert_eq!(http.get(format!("{url}/api/agents")).send().await.unwrap().status(), 401);
    assert_eq!(http.get(format!("{url}/api/agents")).header("X-Widget-Key", "faux").send().await.unwrap().status(), 401);

    // Le chat : agents, infos (avec la partie publique du widget) et fichiers du filtre.
    let agents: Value = wk(http.get(format!("{url}/api/agents"))).send().await.unwrap().json().await.unwrap();
    let agent_id = agents[0]["id"].as_str().unwrap().to_owned();
    let info: Value = wk(http.get(format!("{url}/api/info"))).send().await.unwrap().json().await.unwrap();
    assert_eq!(info["widget"]["title"], "Aide");
    assert_eq!(info["widget"]["accent"], "#123456");
    assert!(info["widget"].get("key").is_none(), "la clé ne doit pas être renvoyée par l'API");
    let files: Value = wk(http.get(format!("{url}/api/agents/{agent_id}/files"))).send().await.unwrap().json().await.unwrap();
    assert_eq!(files, json!(["contrat.md", "facture.md"]));

    // Jamais la recherche brute, la liste des bases ni la réindexation.
    for (method, path) in [("POST", "/api/search"), ("GET", "/api/knowledge"), ("POST", "/api/knowledge/x/index")] {
        let req = if method == "GET" { http.get(format!("{url}{path}")) } else { http.post(format!("{url}{path}")).json(&json!({ "query": "x" })) };
        assert_eq!(wk(req).send().await.unwrap().status(), 403, "{path}");
    }

    // Origine : celle du serveur ou une déclarée passent (la barre finale de la config est ignorée) ; une autre est refusée.
    let host = url.trim_start_matches("http://");
    assert!(wk(http.get(format!("{url}/api/agents"))).header("Origin", format!("http://{host}")).send().await.unwrap().status().is_success());
    let declared = wk(http.get(format!("{url}/api/agents"))).header("Origin", "https://intranet.exemple.fr").send().await.unwrap();
    assert!(declared.status().is_success());
    assert_eq!(declared.headers()["access-control-allow-origin"], "https://intranet.exemple.fr");
    let foreign = wk(http.get(format!("{url}/api/agents"))).header("Origin", "https://pirate.example").send().await.unwrap();
    assert_eq!(foreign.status(), 403);
    assert!(foreign.headers().get("access-control-allow-origin").is_none());

    // La clé d'API admin garde tous les droits.
    assert!(http.post(format!("{url}/api/search")).header("X-API-Key", "admin-secret").json(&json!({ "query": "paiement" })).send().await.unwrap().status().is_success());

    // Préflight d'une origine déclarée.
    let pre = http.request(reqwest::Method::OPTIONS, format!("{url}/api/chat/stream")).header("Origin", "https://intranet.exemple.fr").send().await.unwrap();
    assert_eq!(pre.status(), 204);
    assert!(pre.headers()["access-control-allow-headers"].to_str().unwrap().contains("x-widget-key"));
}

#[tokio::test]
async fn embed_page_script_and_frame_policy() {
    let (url, _dir) = start_cfg(Some("admin-secret"), false, widget_config()).await;
    let http = reqwest::Client::new();

    let embed = http.get(format!("{url}/embed")).send().await.unwrap();
    assert_eq!(embed.headers()["content-security-policy"], "frame-ancestors 'self' https://intranet.exemple.fr");
    assert!(embed.text().await.unwrap().contains("/assets/chat.js"));
    // L'application autonome ne peut être mise en iframe que par elle-même.
    let home = http.get(&url).send().await.unwrap();
    assert_eq!(home.headers()["content-security-policy"], "frame-ancestors 'self'");

    let script = http.get(format!("{url}/widget.js")).send().await.unwrap();
    assert!(script.headers()["content-type"].to_str().unwrap().starts_with("application/javascript"));
    let js = script.text().await.unwrap();
    assert!(js.contains("\"title\":\"Aide\"") && js.contains("/embed"));
    assert!(!js.contains("cle-widget-de-test"), "widget.js ne doit pas contenir la clé");
    for asset in ["/assets/chat.js", "/assets/chat.css"] {
        assert!(http.get(format!("{url}{asset}")).send().await.unwrap().status().is_success(), "{asset}");
    }
}

#[tokio::test]
async fn chat_options_limit_the_search_to_chosen_files_and_bases() {
    let (url, _dir) = start_with(None, true).await;
    let http = reqwest::Client::new();
    let reply: Value = http.post(format!("{url}/api/chat")).json(&json!({ "question": "Que dit le document ?", "files": ["facture.md"], "wide": true, "rerank": false })).send().await.unwrap().json().await.unwrap();
    let paths: Vec<&str> = reply["citations"].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap()).collect();
    assert!(!paths.is_empty() && paths.iter().all(|p| *p == "facture.md"), "{paths:?}");

    // Une base que l'agent ne peut pas interroger n'élargit jamais l'accès : réponse sans source plutôt que fuite.
    let other: Value = http.post(format!("{url}/api/chat")).json(&json!({ "question": "Que dit le document ?", "kbs": ["inconnue"] })).send().await.unwrap().json().await.unwrap();
    assert!(other["citations"].as_array().unwrap().is_empty());
}
