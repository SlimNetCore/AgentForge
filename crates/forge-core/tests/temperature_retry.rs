//! Les modèles qui rejettent `temperature` (HTTP 400) doivent être rappelés sans ce paramètre.

use forge_core::llm::{build_client, ChatMessage, ChatRequest};
use forge_core::models::LlmProvider;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn anthropic_retries_without_temperature() {
    let server = MockServer::start().await;
    // Première requête (avec temperature) : rejetée.
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(body_partial_json(serde_json::json!({"temperature": 0.2})))
        .respond_with(ResponseTemplate::new(400).set_body_string(
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"`temperature` is deprecated for this model."}}"#,
        ))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    // Seconde (sans temperature) : acceptée.
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "content": [{"type": "text", "text": "ok"}],
            "stop_reason": "end_turn"
        })))
        .mount(&server)
        .await;

    let client = build_client(LlmProvider::Anthropic, Some("k".into()), Some(server.uri()));
    let resp = client
        .chat(ChatRequest { model: "m".into(), temperature: 0.2, messages: vec![ChatMessage::user("salut")], tools: vec![] })
        .await;
    assert_eq!(resp.map(|r| r.content).ok().as_deref(), Some("ok"));
}
