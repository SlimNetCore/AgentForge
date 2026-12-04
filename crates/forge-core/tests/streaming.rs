//! Lecture en flux d'une réponse Anthropic : texte transmis au fil de l'eau et appel d'outil reconstitué.

use forge_core::llm::{build_client, ChatMessage, ChatRequest, ToolSpec};
use forge_core::models::LlmProvider;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn anthropic_stream_emits_text_and_rebuilds_tool_call() {
    let sse = [
        r#"{"type":"message_start","message":{"usage":{"input_tokens":12}}}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Je lis "}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"le fichier."}}"#,
        r#"{"type":"content_block_stop","index":0}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"fs_read","input":{}}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"a.txt\"}"}}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":7}}"#,
        r#"{"type":"message_stop"}"#,
    ]
    .iter()
    .map(|d| format!("event: x\ndata: {d}\n\n"))
    .collect::<String>();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(body_partial_json(serde_json::json!({"stream": true})))
        .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(sse))
        .mount(&server)
        .await;

    let client = build_client(LlmProvider::Anthropic, Some("k".into()), Some(server.uri()));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let tools = vec![ToolSpec { name: "fs_read".into(), description: "lit".into(), parameters: serde_json::json!({"type": "object"}) }];
    let resp = client
        .chat_stream(ChatRequest { model: "m".into(), temperature: 0.0, messages: vec![ChatMessage::user("lis")], tools }, &tx)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    drop(tx);

    let mut streamed = String::new();
    while let Some(part) = rx.recv().await {
        streamed.push_str(&part);
    }
    assert_eq!(streamed, "Je lis le fichier.");
    assert_eq!(resp.content, "Je lis le fichier.");
    assert_eq!(resp.tool_calls.len(), 1);
    assert_eq!(resp.tool_calls[0].name, "fs_read");
    assert_eq!(resp.tool_calls[0].arguments, serde_json::json!({"path": "a.txt"}));
    let usage = client.take_usage();
    assert_eq!((usage.input_tokens, usage.output_tokens), (12, 7));
}
