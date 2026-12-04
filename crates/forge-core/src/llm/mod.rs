//! Abstraction multi-LLM : OpenAI, Ollama (API compatible OpenAI) et Anthropic.

mod anthropic;
mod openai;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoreResult;
use crate::models::LlmProvider;

pub use anthropic::AnthropicClient;
pub use openai::OpenAiClient;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    /// Appels d'outils demandés par l'assistant.
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    /// Pour `Role::Tool` : identifiant de l'appel auquel on répond.
    #[serde(default)]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self { role, content: content.into(), tool_calls: vec![], tool_call_id: None }
    }
    pub fn system(c: impl Into<String>) -> Self {
        Self::new(Role::System, c)
    }
    pub fn user(c: impl Into<String>) -> Self {
        Self::new(Role::User, c)
    }
    pub fn assistant(c: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self { role: Role::Assistant, content: c.into(), tool_calls, tool_call_id: None }
    }
    pub fn tool_result(id: impl Into<String>, c: impl Into<String>) -> Self {
        Self { role: Role::Tool, content: c.into(), tool_calls: vec![], tool_call_id: Some(id.into()) }
    }
}

/// Description d'un outil exposée au modèle (schéma JSON des paramètres).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub temperature: f64,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
}

#[derive(Debug, Clone)]
pub struct ChatResponse {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
}

/// Nombre maximal de relances quand une réponse est coupée par la limite de sortie.
pub(crate) const MAX_CONTINUATIONS: usize = 8;
pub(crate) const CONTINUE_PROMPT: &str = "Continue exactement là où tu t'es arrêté, sans répéter ce qui précède ni introduction.";

/// Jetons consommés (cumul depuis la dernière lecture).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// Compteur partagé par les clients LLM.
#[derive(Debug, Default)]
pub(crate) struct UsageCounter(std::sync::Mutex<Usage>);

impl UsageCounter {
    pub(crate) fn add(&self, input: Option<u64>, output: Option<u64>) {
        let mut u = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        u.input_tokens += input.unwrap_or(0);
        u.output_tokens += output.unwrap_or(0);
    }

    pub(crate) fn take(&self) -> Usage {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

#[async_trait]
pub trait LlmClient: Send + Sync {
    async fn chat(&self, req: ChatRequest) -> CoreResult<ChatResponse>;

    /// Jetons consommés depuis le dernier appel à cette méthode (remet le compteur à zéro).
    fn take_usage(&self) -> Usage {
        Usage::default()
    }

    /// Identifiants des modèles disponibles ; sert aussi de test de connexion / d'authentification.
    async fn list_models(&self) -> CoreResult<Vec<String>> {
        Ok(Vec::new())
    }

    /// Variante streaming : chaque fragment de texte est envoyé sur `tx` au fil de l'eau ;
    /// la réponse complète est renvoyée à la fin. Pas d'outils en streaming.
    /// Implémentation par défaut : réponse unique en un seul fragment.
    async fn chat_stream(
        &self,
        req: ChatRequest,
        tx: &tokio::sync::mpsc::UnboundedSender<String>,
    ) -> CoreResult<ChatResponse> {
        let resp = self.chat(req).await?;
        if !resp.content.is_empty() {
            // Récepteur fermé = l'appelant ne veut plus la suite ; sans conséquence ici.
            let _ = tx.send(resp.content.clone());
        }
        Ok(resp)
    }
}

/// Lit un flux Server-Sent Events et appelle `f` avec le contenu de chaque ligne `data:`.
pub(crate) async fn for_each_sse_data(
    resp: reqwest::Response,
    mut f: impl FnMut(&str) -> CoreResult<()>,
) -> CoreResult<()> {
    use futures_util::StreamExt;
    let mut stream = resp.bytes_stream();
    // Tampon d'octets : un caractère UTF-8 peut être coupé entre deux paquets réseau.
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        buf.extend_from_slice(&chunk.map_err(|e| crate::error::CoreError::Llm(e.to_string()))?);
        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            if let Some(data) = line.trim().strip_prefix("data:") {
                f(data.trim())?;
            }
        }
    }
    Ok(())
}

/// Client prêt à l'emploi pour un fournisseur : la clé API est lue dans le trousseau
/// (facultative pour Ollama).
pub async fn client_for(
    provider: LlmProvider,
    secrets: &crate::secrets::SecretStore,
) -> CoreResult<Box<dyn LlmClient>> {
    use crate::error::CoreError;
    let api_key = match secrets.get(&crate::secrets::llm_key(provider.as_str())).await {
        Ok(k) => Some(k),
        Err(CoreError::SecretNotFound(_)) if provider == LlmProvider::Ollama => None,
        Err(e) => return Err(e),
    };
    Ok(build_client(provider, api_key, None))
}

/// Construit le client adapté au fournisseur. `api_key` est requis sauf pour Ollama.
pub fn build_client(
    provider: LlmProvider,
    api_key: Option<String>,
    base_url: Option<String>,
) -> Box<dyn LlmClient> {
    match provider {
        LlmProvider::OpenAi => Box::new(OpenAiClient::new(
            base_url.unwrap_or_else(|| "https://api.openai.com/v1".into()),
            api_key,
        )),
        LlmProvider::Ollama => Box::new(OpenAiClient::new(
            base_url.unwrap_or_else(|| "http://localhost:11434/v1".into()),
            api_key,
        )),
        LlmProvider::Anthropic => Box::new(AnthropicClient::new(
            base_url.unwrap_or_else(|| "https://api.anthropic.com".into()),
            api_key.unwrap_or_default(),
        )),
    }
}

pub(crate) async fn check_status(resp: reqwest::Response) -> CoreResult<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let body = resp.text().await.unwrap_or_default();
    Err(crate::error::CoreError::Llm(format!("HTTP {status}: {body}")))
}

/// Extrait les identifiants de la réponse `{"data":[{"id":...}]}` (OpenAI, Anthropic, Ollama /v1).
pub(crate) fn parse_model_ids(v: &serde_json::Value) -> Vec<String> {
    let mut ids: Vec<String> = v
        .get("data")
        .and_then(|d| d.as_array())
        .map(|a| a.iter().filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(str::to_owned)).collect())
        .unwrap_or_default();
    ids.sort();
    ids.dedup();
    ids
}

/// Envoie `body` ; si le fournisseur répond 400 en rejetant `temperature` (modèles qui ne
/// l'acceptent plus), renvoie la requête une fois sans ce paramètre.
pub(crate) async fn send_dropping_temperature<F>(body: &serde_json::Value, build: F) -> crate::error::CoreResult<reqwest::Response>
where
    F: Fn(&serde_json::Value) -> reqwest::RequestBuilder,
{
    use crate::error::CoreError;
    let resp = build(body).send().await.map_err(|e| CoreError::Llm(e.to_string()))?;
    if resp.status() != reqwest::StatusCode::BAD_REQUEST || body.get("temperature").is_none() {
        return check_status(resp).await;
    }
    let text = resp.text().await.unwrap_or_default();
    if !text.contains("temperature") {
        return Err(CoreError::Llm(format!("HTTP 400 Bad Request: {text}")));
    }
    tracing::warn!("model rejected `temperature`; retrying without it");
    let mut retry = body.clone();
    if let Some(o) = retry.as_object_mut() {
        o.remove("temperature");
    }
    let resp = build(&retry).send().await.map_err(|e| CoreError::Llm(e.to_string()))?;
    check_status(resp).await
}
