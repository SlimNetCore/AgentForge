//! Une réponse coupée par la limite de sortie doit être poursuivie puis recollée.

use forge_core::llm::{build_client, ChatMessage, ChatRequest};
use forge_core::models::LlmProvider;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn anthropic_continues_after_max_tokens() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "content": [{"type": "text", "text": "Chapitre 1 ... Chapitre 3. "}],
            "stop_reason": "max_tokens"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "content": [{"type": "text", "text": "Chapitre 4. Fin."}],
            "stop_reason": "end_turn"
        })))
        .mount(&server)
        .await;

    let client = build_client(LlmProvider::Anthropic, Some("k".into()), Some(server.uri()));
    let resp = client
        .chat(ChatRequest { model: "m".into(), temperature: 0.2, messages: vec![ChatMessage::user("livre")], tools: vec![] })
        .await;
    assert_eq!(resp.map(|r| r.content).ok().as_deref(), Some("Chapitre 1 ... Chapitre 3. Chapitre 4. Fin."));
}
