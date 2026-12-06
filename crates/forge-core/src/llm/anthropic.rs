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

/// Point de cache à poser sur un bloc : tout ce qui précède est relu à environ 10 % du prix d'entrée
/// (écriture : 125 %), tant qu'il est renvoyé à l'identique dans les cinq minutes. Un préfixe trop court
/// (moins d'environ 1 000 à 4 000 jetons selon le modèle) n'est simplement pas mis en cache.
fn cache_mark() -> Value {
    json!({"type": "ephemeral"})
}

/// Marque le dernier bloc du dernier message : dans une boucle d'outils, chaque tour relit ainsi tout
/// l'historique précédent depuis le cache au lieu de le payer plein tarif.
fn cache_last_message(messages: &mut [Value]) {
    let Some(last) = messages.last_mut() else { return };
    if let Some(text) = last["content"].as_str().map(str::to_owned) {
        last["content"] = json!([{"type": "text", "text": text}]);
    }
    if let Some(block) = last["content"].as_array_mut().and_then(|a| a.last_mut()) {
        block["cache_control"] = cache_mark();
    }
}

/// Jetons d'entrée facturés, pondérés : lecture du cache à 10 %, écriture à 125 %. Le budget et les coûts
/// affichés reflètent ainsi l'économie réelle (le champ `input_tokens` seul n'inclut pas le cache).
fn billed_input(usage: &Value) -> Option<u64> {
    let n = |k: &str| usage[k].as_u64().unwrap_or(0);
    usage["input_tokens"].as_u64()?;
    Some(n("input_tokens") + n("cache_creation_input_tokens") * 5 / 4 + n("cache_read_input_tokens") / 10)
}

/// Ce que le cache a évité de payer, en jetons d'entrée plein tarif : 90 % des lectures, moins le
/// surcoût de 25 % des écritures.
fn cache_saved(usage: &Value) -> u64 {
    let n = |k: &str| usage[k].as_u64().unwrap_or(0);
    (n("cache_read_input_tokens") * 9 / 10).saturating_sub(n("cache_creation_input_tokens") / 4)
}

impl AnthropicClient {
    fn body(req: &ChatRequest, stream: bool) -> Value {
        let (system, mut messages) = encode(req);
        cache_last_message(&mut messages);
        let mut body = json!({
            "model": req.model,
            // En flux, pas de délai d'attente à craindre : on laisse de la place aux longs fichiers.
            "max_tokens": if stream { 32000 } else { 16000 },
            "temperature": req.temperature,
            "messages": messages,
        });
        if stream {
            body["stream"] = json!(true);
        }
        if supports_fallbacks(&req.model) {
            // Un refus des filtres de sécurité est rejoué côté serveur sur un autre modèle.
            body["fallbacks"] = json!("default");
        }
        if !system.is_empty() {
            body["system"] = json!([{"type": "text", "text": system, "cache_control": cache_mark()}]);
        }
        if !req.tools.is_empty() {
            let mut tools: Vec<Value> = req.tools.iter().map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters})).collect();
            // Les outils précèdent le système dans le préfixe : un point de cache sur le dernier couvre toutes les définitions.
            if let Some(last) = tools.last_mut() {
                last["cache_control"] = cache_mark();
            }
            body["tools"] = json!(tools);
        }
        body
    }

    async fn send(&self, body: &Value) -> CoreResult<reqwest::Response> {
        let post = |b: &Value| {
            let req = self
                .http
                .post(format!("{}/v1/messages", self.base_url))
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", "2023-06-01");
            let req = if b.get("fallbacks").is_some() { req.header("anthropic-beta", FALLBACK_BETA) } else { req };
            req.json(b)
        };
        match super::send_dropping_temperature(body, post).await {
            // Le repli n'est pas accepté (modèle, compte ou passerelle) : on refait l'appel sans lui.
            Err(CoreError::Llm(e)) if body.get("fallbacks").is_some() && e.contains("fallback") => {
                tracing::warn!(error = %e, "`fallbacks` rejected; retrying without it");
                let mut plain = body.clone();
                if let Some(o) = plain.as_object_mut() {
                    o.remove("fallbacks");
                }
                super::send_dropping_temperature(&plain, post).await
            }
            // Passerelle compatible qui ne connaît pas le cache de contexte : on refait l'appel sans.
            Err(CoreError::Llm(e)) if e.contains("cache_control") => {
                tracing::warn!(error = %e, "`cache_control` rejected; retrying without prompt caching");
                let mut plain = body.clone();
                strip_cache_control(&mut plain);
                super::send_dropping_temperature(&plain, post).await
            }
            other => other,
        }
    }
}

fn strip_cache_control(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.remove("cache_control");
            o.values_mut().for_each(strip_cache_control);
        }
        Value::Array(a) => a.iter_mut().for_each(strip_cache_control),
        _ => {}
    }
}

const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// Modèles pour lesquels l'API sait rejouer un refus sur un autre modèle (`fallbacks: "default"`).
fn supports_fallbacks(model: &str) -> bool {
    ["fable-5", "mythos-5", "opus-5", "sonnet-5-5"].iter().any(|m| model.contains(m))
}

/// Résultat d'un appel à l'API.
struct Call {
    content: String,
    tool_calls: Vec<ToolCall>,
    stop: Option<String>,
    /// Catégorie du refus (`stop_details.category`), si le fournisseur la donne.
    category: Option<String>,
}

type Deltas<'a> = Option<&'a tokio::sync::mpsc::UnboundedSender<String>>;

impl AnthropicClient {
    /// Un appel à l'API : (texte, appels d'outils, raison d'arrêt). Avec `tx`, la réponse est lue en
    /// flux (SSE) et chaque fragment de texte est transmis au fil de l'eau, outils compris.
    async fn call_once(&self, req: &ChatRequest, tx: Deltas<'_>) -> CoreResult<Call> {
        let Some(tx) = tx else {
            let v: Value = self
                .send(&Self::body(req, false))
                .await?
                .json()
                .await
                .map_err(|e| CoreError::Llm(e.to_string()))?;
            self.usage.add(billed_input(&v["usage"]), v["usage"]["output_tokens"].as_u64());
            self.usage.add_cache_saved(cache_saved(&v["usage"]));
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
                    // Bascule sur le modèle de repli : ce qui précède vient de la tentative refusée.
                    Some("fallback") => {
                        content.clear();
                        tool_calls.clear();
                    }
                    _ => {}
                }
            }
            return Ok(Call {
                content,
                tool_calls,
                stop: v["stop_reason"].as_str().map(str::to_owned),
                category: v["stop_details"]["category"].as_str().map(str::to_owned),
            });
        };

        let resp = self.send(&Self::body(req, true)).await?;
        let mut content = String::new();
        // (id, nom, JSON des arguments reçu par morceaux)
        let mut tools: Vec<(String, String, String)> = Vec::new();
        let mut in_tool = false;
        let mut stop: Option<String> = None;
        let mut category: Option<String> = None;
        let (mut tokens_in, mut tokens_out) = (None, None);
        super::for_each_sse_data(resp, |data| {
            let Ok(v) = serde_json::from_str::<Value>(data) else { return Ok(()) };
            match v["type"].as_str() {
                Some("message_start") => {
                    tokens_in = billed_input(&v["message"]["usage"]);
                    self.usage.add_cache_saved(cache_saved(&v["message"]["usage"]));
                }
                Some("content_block_start") => {
                    if v["content_block"]["type"] == "fallback" {
                        // Bascule sur le modèle de repli : ce qui précède vient de la tentative refusée.
                        tracing::info!("provider safety refusal; the answer continues on the fallback model");
                        content.clear();
                        tools.clear();
                    }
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
                    if let Some(c) = v["delta"]["stop_details"]["category"].as_str() {
                        category = Some(c.to_owned());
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
        // Réponse coupée par la limite de sortie au milieu d'un appel d'outil : ses arguments sont
        // incomplets (parfois encore vides). On le marque, pour qu'il ne soit pas exécuté tel quel.
        let cut_last = in_tool && stop.as_deref() == Some("max_tokens");
        let last = tools.len().saturating_sub(1);
        let tool_calls = tools
            .into_iter()
            .enumerate()
            .map(|(i, (id, name, args))| {
                let arguments = match super::parse_tool_args(&args) {
                    v if cut_last && i == last && v.as_object().is_some_and(serde_json::Map::is_empty) => {
                        json!({ super::TRUNCATED_ARGS: args.chars().count() })
                    }
                    v => v,
                };
                ToolCall { id, name, arguments }
            })
            .collect();
        Ok(Call { content, tool_calls, stop, category })
    }

    /// Boucle commune : relance quand la réponse est coupée par `max_tokens` et recolle les morceaux.
    async fn run(&self, mut req: ChatRequest, tx: Deltas<'_>) -> CoreResult<ChatResponse> {
        let mut full = String::new();
        for _ in 0..=super::MAX_CONTINUATIONS {
            let Call { content, tool_calls, stop, category } = self.call_once(&req, tx).await?;
            // Refus des filtres de sécurité : le texte ou les appels d'outil déjà reçus sont partiels et
            // ne doivent pas être utilisés. On le dit tel quel au lieu de rendre une « réponse vide ».
            if stop.as_deref() == Some("refusal") {
                let category = category.unwrap_or_else(|| "non précisée".to_owned());
                tracing::warn!(%category, model = %req.model, "anthropic refused to answer (safety classifier)");
                return Err(CoreError::Refused(category));
            }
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

    #[test]
    fn prompt_cache_marks_tools_system_and_last_message() {
        let req = ChatRequest {
            model: "m".into(),
            temperature: 0.0,
            tools: vec![
                crate::llm::ToolSpec { name: "a".into(), description: "d".into(), parameters: json!({}) },
                crate::llm::ToolSpec { name: "b".into(), description: "d".into(), parameters: json!({}) },
            ],
            messages: vec![ChatMessage::system("sys"), ChatMessage::user("go")],
        };
        let body = AnthropicClient::body(&req, false);
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
        assert!(body["tools"][0].get("cache_control").is_none());
        assert_eq!(body["tools"][1]["cache_control"]["type"], "ephemeral");
        assert_eq!(body["messages"][0]["content"][0]["cache_control"]["type"], "ephemeral");
        let mut plain = body.clone();
        strip_cache_control(&mut plain);
        assert!(!plain.to_string().contains("cache_control"));
    }

    #[test]
    fn cache_reads_are_billed_at_a_tenth_and_writes_at_125_percent() {
        let u = json!({"input_tokens": 100, "cache_creation_input_tokens": 400, "cache_read_input_tokens": 1000});
        assert_eq!(cache_saved(&u), 800);
        assert_eq!(cache_saved(&json!({"input_tokens": 100, "cache_creation_input_tokens": 400})), 0);
        assert_eq!(billed_input(&u), Some(100 + 500 + 100));
        assert_eq!(billed_input(&json!({})), None);
    }
}
