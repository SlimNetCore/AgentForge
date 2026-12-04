//! Client Anthropic Messages API (avec tool use).

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{check_status, ChatMessage, ChatRequest, ChatResponse, LlmClient, Role, ToolCall};
use crate::error::{CoreError, CoreResult};

pub struct AnthropicClient {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    usage: super::UsageCounter,
}

impl AnthropicClient {
    pub fn new(base_url: String, api_key: String) -> Self {
        Self { http: reqwest::Client::new(), base_url: base_url.trim_end_matches('/').into(), api_key, usage: Default::default() }
    }
}

/// Convertit l'historique : `system` est séparé ; les résultats d'outils deviennent
/// des blocs `tool_result` dans un message `user` (fusionnés s'ils sont consécutifs).
fn encode(req: &ChatRequest) -> (String, Vec<Value>) {
    let mut system = String::new();
    let mut out: Vec<Value> = Vec::new();
    for m in &req.messages {
        match m.role {
            Role::System => {
                if !system.is_empty() {
                    system.push_str("\n\n");
                }
                system.push_str(&m.content);
            }
            Role::User => out.push(json!({"role": "user", "content": m.content})),
            Role::Assistant => {
                let mut blocks = Vec::new();
                if !m.content.is_empty() {
                    blocks.push(json!({"type": "text", "text": m.content}));
                }
                for c in &m.tool_calls {
                    blocks.push(json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments}));
                }
                // Anthropic refuse un message assistant vide : on l'omet.
                if !blocks.is_empty() {
                    out.push(json!({"role": "assistant", "content": blocks}));
                }
            }
            Role::Tool => {
                let block = json!({"type": "tool_result", "tool_use_id": m.tool_call_id, "content": m.content});
                let merged = out.last_mut().and_then(|last| {
                    let is_tool_user = last["role"] == "user" && last["content"].is_array();
                    if is_tool_user { last["content"].as_array_mut() } else { None }
                });
                match merged {
                    Some(arr) => arr.push(block),
                    None => out.push(json!({"role": "user", "content": [block]})),
                }
            }
        }
    }
    (system, out)
}

impl AnthropicClient {
    fn body(req: &ChatRequest, stream: bool) -> Value {
        let (system, messages) = encode(req);
        let mut body = json!({
            "model": req.model,
            "max_tokens": 16000,
            "temperature": req.temperature,
            "messages": messages,
        });
        if stream {
            body["stream"] = json!(true);
        }
        if !system.is_empty() {
            body["system"] = json!(system);
        }
        if !req.tools.is_empty() {
            body["tools"] = req
                .tools
                .iter()
                .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters}))
                .collect();
        }
        body
    }

    async fn send(&self, body: &Value) -> CoreResult<reqwest::Response> {
        super::send_dropping_temperature(body, |b| {
            self.http
                .post(format!("{}/v1/messages", self.base_url))
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", "2023-06-01")
                .json(b)
        })
        .await
    }
}

type Deltas<'a> = Option<&'a tokio::sync::mpsc::UnboundedSender<String>>;

impl AnthropicClient {
    /// Un appel à l'API : (texte, appels d'outils, raison d'arrêt). Avec `tx`, la réponse est lue en
    /// flux (SSE) et chaque fragment de texte est transmis au fil de l'eau, outils compris.
    async fn call_once(&self, req: &ChatRequest, tx: Deltas<'_>) -> CoreResult<(String, Vec<ToolCall>, Option<String>)> {
        let Some(tx) = tx else {
            let v: Value = self
                .send(&Self::body(req, false))
                .await?
                .json()
                .await
                .map_err(|e| CoreError::Llm(e.to_string()))?;
            self.usage.add(v["usage"]["input_tokens"].as_u64(), v["usage"]["output_tokens"].as_u64());
            let mut content = String::new();
            let mut tool_calls = Vec::new();
            for block in v["content"].as_array().map(Vec::as_slice).unwrap_or_default() {
                match block["type"].as_str() {
                    Some("text") => content.push_str(block["text"].as_str().unwrap_or_default()),
                    Some("tool_use") => tool_calls.push(ToolCall {
                        id: block["id"].as_str().unwrap_or("call").to_owned(),
                        name: block["name"].as_str().unwrap_or_default().to_owned(),
                        arguments: block["input"].clone(),
                    }),
                    _ => {}
                }
            }
            return Ok((content, tool_calls, v["stop_reason"].as_str().map(str::to_owned)));
        };

        let resp = self.send(&Self::body(req, true)).await?;
        let mut content = String::new();
        // (id, nom, JSON des arguments reçu par morceaux)
        let mut tools: Vec<(String, String, String)> = Vec::new();
        let mut in_tool = false;
        let mut stop: Option<String> = None;
        let (mut tokens_in, mut tokens_out) = (None, None);
        super::for_each_sse_data(resp, |data| {
            let Ok(v) = serde_json::from_str::<Value>(data) else { return Ok(()) };
            match v["type"].as_str() {
                Some("message_start") => tokens_in = v["message"]["usage"]["input_tokens"].as_u64(),
                Some("content_block_start") => {
                    in_tool = v["content_block"]["type"] == "tool_use";
                    if in_tool {
                        tools.push((
                            v["content_block"]["id"].as_str().unwrap_or("call").to_owned(),
                            v["content_block"]["name"].as_str().unwrap_or_default().to_owned(),
                            String::new(),
                        ));
                    }
                }
                Some("content_block_delta") => match v["delta"]["type"].as_str() {
                    Some("text_delta") => {
                        if let Some(t) = v["delta"]["text"].as_str() {
                            content.push_str(t);
                            // Récepteur fermé = plus personne n'affiche le flux ; sans conséquence.
                            let _ = tx.send(t.to_owned());
                        }
                    }
                    Some("input_json_delta") if in_tool => {
                        if let (Some(last), Some(part)) = (tools.last_mut(), v["delta"]["partial_json"].as_str()) {
                            last.2.push_str(part);
                        }
                    }
                    _ => {}
                },
                Some("message_delta") => {
                    if let Some(r) = v["delta"]["stop_reason"].as_str() {
                        stop = Some(r.to_owned());
                    }
                    if let Some(n) = v["usage"]["output_tokens"].as_u64() {
                        tokens_out = Some(n);
                    }
                }
                Some("error") => {
                    return Err(CoreError::Llm(format!("stream error: {}", v["error"]["message"].as_str().unwrap_or("unknown"))));
                }
                _ => {}
            }
            Ok(())
        })
        .await?;
        self.usage.add(tokens_in, tokens_out);
        let tool_calls = tools
            .into_iter()
            .map(|(id, name, args)| ToolCall {
                id,
                name,
                arguments: if args.trim().is_empty() { json!({}) } else { serde_json::from_str(&args).unwrap_or_else(|_| json!({})) },
            })
            .collect();
        Ok((content, tool_calls, stop))
    }

    /// Boucle commune : relance quand la réponse est coupée par `max_tokens` et recolle les morceaux.
    async fn run(&self, mut req: ChatRequest, tx: Deltas<'_>) -> CoreResult<ChatResponse> {
        let mut full = String::new();
        for _ in 0..=super::MAX_CONTINUATIONS {
            let (content, tool_calls, stop) = self.call_once(&req, tx).await?;
            full.push_str(&content);
            if full.trim().is_empty() && tool_calls.is_empty() {
                tracing::warn!(stop_reason = ?stop, "anthropic returned no text");
            }
            let truncated = stop.as_deref() == Some("max_tokens");
            if !truncated || !tool_calls.is_empty() || content.is_empty() {
                return Ok(ChatResponse { content: full, tool_calls });
            }
            tracing::info!("answer truncated by max_tokens; asking the model to continue");
            req.messages.push(ChatMessage::assistant(&content, vec![]));
            req.messages.push(ChatMessage::user(super::CONTINUE_PROMPT));
        }
        Ok(ChatResponse { content: full, tool_calls: Vec::new() })
    }
}

#[async_trait]
impl LlmClient for AnthropicClient {
    fn take_usage(&self) -> super::Usage {
        self.usage.take()
    }

    async fn list_models(&self) -> CoreResult<Vec<String>> {
        let resp = self
            .http
            .get(format!("{}/v1/models?limit=100", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .send()
            .await
            .map_err(|e| CoreError::Llm(e.to_string()))?;
        let v: Value = check_status(resp).await?.json().await.map_err(|e| CoreError::Llm(e.to_string()))?;
        Ok(super::parse_model_ids(&v))
    }

    async fn chat_stream(
        &self,
        req: ChatRequest,
        tx: &tokio::sync::mpsc::UnboundedSender<String>,
    ) -> CoreResult<ChatResponse> {
        self.run(req, Some(tx)).await
    }

    async fn chat(&self, req: ChatRequest) -> CoreResult<ChatResponse> {
        self.run(req, None).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ChatMessage;

    #[test]
    fn merges_consecutive_tool_results() {
        let req = ChatRequest {
            model: "m".into(),
            temperature: 0.0,
            tools: vec![],
            messages: vec![
                ChatMessage::system("sys"),
                ChatMessage::user("go"),
                ChatMessage::assistant("", vec![
                    ToolCall { id: "a".into(), name: "x".into(), arguments: json!({}) },
                    ToolCall { id: "b".into(), name: "y".into(), arguments: json!({}) },
                ]),
                ChatMessage::tool_result("a", "ra"),
                ChatMessage::tool_result("b", "rb"),
            ],
        };
        let (system, msgs) = encode(&req);
        assert_eq!(system, "sys");
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[2]["content"].as_array().map(Vec::len), Some(2));
    }
}
