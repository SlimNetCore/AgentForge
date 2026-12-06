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
    let config = AppConfig { name: "Démo".into(), ..AppConfig::default() };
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
    assert!(chat.contains("/api/chat/stream"));
    let docs = http.get(format!("{url}/docs")).send().await.unwrap().text().await.unwrap();
    assert!(docs.contains("SwaggerUIBundle"));
    let js = http.get(format!("{url}/docs/swagger-ui-bundle.js")).send().await.unwrap();
    assert!(js.status().is_success());
    assert!(js.headers()["content-type"].to_str().unwrap().starts_with("application/javascript"));

    let spec: Value = http.get(format!("{url}/openapi.json")).send().await.unwrap().json().await.unwrap();
    assert_eq!(spec["openapi"], "3.0.3");
    for path in ["/api/chat", "/api/chat/stream", "/api/search", "/api/agents", "/api/knowledge", "/api/knowledge/{id}/index", "/api/health", "/api/info"] {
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
