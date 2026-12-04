//! Client Chat Completions compatible OpenAI (sert aussi pour Ollama via `/v1`).

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{check_status, ChatMessage, ChatRequest, ChatResponse, LlmClient, Role, ToolCall};
use crate::error::{CoreError, CoreResult};

pub struct OpenAiClient {
    http: reqwest::Client,
    base_url: String,
    api_key: Option<String>,
    usage: super::UsageCounter,
}

impl OpenAiClient {
    pub fn new(base_url: String, api_key: Option<String>) -> Self {
        Self { http: reqwest::Client::new(), base_url: base_url.trim_end_matches('/').into(), api_key, usage: Default::default() }
    }

    fn encode_messages(req: &ChatRequest) -> Vec<Value> {
        req.messages
            .iter()
            .map(|m| match m.role {
                Role::Tool => json!({"role": "tool", "tool_call_id": m.tool_call_id, "content": m.content}),
                Role::Assistant if !m.tool_calls.is_empty() => json!({
                    "role": "assistant",
                    "content": m.content,
                    "tool_calls": m.tool_calls.iter().map(|c| json!({
                        "id": c.id, "type": "function",
                        "function": {"name": c.name, "arguments": c.arguments.to_string()}
                    })).collect::<Vec<_>>()
                }),
                Role::System => json!({"role": "system", "content": m.content}),
                Role::User => json!({"role": "user", "content": m.content}),
                Role::Assistant => json!({"role": "assistant", "content": m.content}),
            })
            .collect()
    }
}

impl OpenAiClient {
    fn body(req: &ChatRequest, stream: bool) -> Value {
        let mut body = json!({
            "model": req.model,
            "temperature": req.temperature,
            "messages": Self::encode_messages(req),
        });
        if stream {
            body["stream"] = json!(true);
        }
        if !req.tools.is_empty() {
            body["tools"] = req
                .tools
                .iter()
                .map(|t| json!({"type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.parameters}}))
                .collect();
        }
        body
    }

    async fn send(&self, body: &Value) -> CoreResult<reqwest::Response> {
        super::send_dropping_temperature(body, |b| {
            let mut rb = self.http.post(format!("{}/chat/completions", self.base_url)).json(b);
            if let Some(k) = &self.api_key {
                rb = rb.bearer_auth(k);
            }
            rb
        })
        .await
    }
}

#[async_trait]
impl LlmClient for OpenAiClient {
    fn take_usage(&self) -> super::Usage {
        self.usage.take()
    }

    async fn list_models(&self) -> CoreResult<Vec<String>> {
        let mut rb = self.http.get(format!("{}/models", self.base_url));
        if let Some(key) = &self.api_key {
            rb = rb.bearer_auth(key);
        }
        let resp = rb.send().await.map_err(|e| CoreError::Llm(e.to_string()))?;
        let v: Value = check_status(resp).await?.json().await.map_err(|e| CoreError::Llm(e.to_string()))?;
        Ok(super::parse_model_ids(&v))
    }

    async fn chat(&self, mut req: ChatRequest) -> CoreResult<ChatResponse> {
        let mut full = String::new();
        for _ in 0..=super::MAX_CONTINUATIONS {
            let resp = self.send(&Self::body(&req, false)).await?;
            let v: Value = resp.json().await.map_err(|e| CoreError::Llm(e.to_string()))?;
            self.usage.add(v["usage"]["prompt_tokens"].as_u64(), v["usage"]["completion_tokens"].as_u64());
            let mut parsed = parse_response(&v)?;
            full.push_str(&parsed.content);
            // Réponse coupée par la limite de sortie : on demande la suite et on recolle.
            let truncated = v.pointer("/choices/0/finish_reason").and_then(Value::as_str) == Some("length");
            if !truncated || !parsed.tool_calls.is_empty() {
                parsed.content = full;
                return Ok(parsed);
            }
            req.messages.push(ChatMessage::assistant(&parsed.content, vec![]));
            req.messages.push(ChatMessage::user(super::CONTINUE_PROMPT));
        }
        Ok(ChatResponse { content: full, tool_calls: Vec::new() })
    }

    async fn chat_stream(
        &self,
        req: ChatRequest,
        tx: &tokio::sync::mpsc::UnboundedSender<String>,
    ) -> CoreResult<ChatResponse> {
        if !req.tools.is_empty() {
            return self.chat(req).await;
        }
        let resp = self.send(&Self::body(&req, true)).await?;
        let mut content = String::new();
        super::for_each_sse_data(resp, |data| {
            if data == "[DONE]" {
                return Ok(());
            }
            let v: Value = serde_json::from_str(data).map_err(|e| CoreError::Llm(e.to_string()))?;
            if let Some(delta) = v.pointer("/choices/0/delta/content").and_then(Value::as_str) {
                content.push_str(delta);
                let _ = tx.send(delta.to_owned());
            }
            Ok(())
        })
        .await?;
        Ok(ChatResponse { content, tool_calls: vec![] })
    }
}

pub(crate) fn parse_response(v: &Value) -> CoreResult<ChatResponse> {
    let msg = v
        .pointer("/choices/0/message")
        .ok_or_else(|| CoreError::Llm(format!("unexpected response: {v}")))?;
    let content = msg.get("content").and_then(Value::as_str).unwrap_or_default().to_owned();
    let tool_calls = msg
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|calls| {
            calls
                .iter()
                .map(|c| {
                    let raw = c.pointer("/function/arguments");
                    // Les arguments arrivent en chaîne JSON ; Ollama peut renvoyer un objet.
                    let arguments = match raw {
                        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                        Some(other) => other.clone(),
                        None => json!({}),
                    };
                    ToolCall {
                        id: c.get("id").and_then(Value::as_str).unwrap_or("call").to_owned(),
                        name: c.pointer("/function/name").and_then(Value::as_str).unwrap_or_default().to_owned(),
                        arguments,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ChatResponse { content, tool_calls })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tool_calls() {
        let v = json!({"choices": [{"message": {"content": null, "tool_calls": [
            {"id": "c1", "type": "function", "function": {"name": "read_file", "arguments": "{\"path\":\"a\"}"}}
        ]}}]});
        let r = parse_response(&v).unwrap_or_else(|_| ChatResponse { content: String::new(), tool_calls: vec![] });
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!(r.tool_calls[0].arguments["path"], "a");
    }
}
