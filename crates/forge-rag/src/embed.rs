//! Génération d'embeddings : Ollama (local), OpenAI (cloud) et un embedder lexical hors ligne.

use std::sync::Arc;

use async_trait::async_trait;
use forge_core::secrets::{llm_key, SecretStore};
use serde_json::{json, Value};

use crate::error::{RagError, RagResult};

#[async_trait]
pub trait Embedder: Send + Sync {
    async fn embed(&self, texts: &[String]) -> RagResult<Vec<Vec<f32>>>;
}

fn http_err(e: reqwest::Error) -> RagError {
    RagError::Embedding(e.to_string())
}

async fn post_json(rb: reqwest::RequestBuilder) -> RagResult<Value> {
    let resp = rb.send().await.map_err(http_err)?;
    let status = resp.status();
    let text = resp.text().await.map_err(http_err)?;
    if !status.is_success() {
        return Err(RagError::Embedding(format!("HTTP {status}: {text}")));
    }
    serde_json::from_str(&text).map_err(RagError::from)
}

fn parse_vectors(arr: &[Value]) -> RagResult<Vec<Vec<f32>>> {
    arr.iter()
        .map(|v| {
            v.as_array()
                .ok_or_else(|| RagError::Embedding("embedding is not an array".into()))
                .map(|a| a.iter().filter_map(Value::as_f64).map(|f| f as f32).collect())
        })
        .collect()
}

pub struct OllamaEmbedder {
    http: reqwest::Client,
    base_url: String,
    model: String,
}

#[async_trait]
impl Embedder for OllamaEmbedder {
    async fn embed(&self, texts: &[String]) -> RagResult<Vec<Vec<f32>>> {
        let v = post_json(
            self.http.post(format!("{}/api/embed", self.base_url)).json(&json!({"model": self.model, "input": texts})),
        )
        .await?;
        let arr = v.get("embeddings").and_then(Value::as_array).ok_or_else(|| RagError::Embedding("missing embeddings".into()))?;
        parse_vectors(arr)
    }
}

pub struct OpenAiEmbedder {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
}

#[async_trait]
impl Embedder for OpenAiEmbedder {
    async fn embed(&self, texts: &[String]) -> RagResult<Vec<Vec<f32>>> {
        let v = post_json(
            self.http
                .post(format!("{}/embeddings", self.base_url))
                .bearer_auth(&self.api_key)
                .json(&json!({"model": self.model, "input": texts})),
        )
        .await?;
        let data = v.get("data").and_then(Value::as_array).ok_or_else(|| RagError::Embedding("missing data".into()))?;
        let embeddings: Vec<Value> = data.iter().filter_map(|d| d.get("embedding").cloned()).collect();
        parse_vectors(&embeddings)
    }
}

/// Embedder lexical (« feature hashing » d'un sac de mots) : aucun modèle ni réseau requis.
/// Qualité inférieure à un vrai modèle, mais utile hors ligne et pour les tests.
pub struct HashEmbedder {
    pub dim: usize,
}

fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

impl HashEmbedder {
    fn vectorize(&self, text: &str) -> Vec<f32> {
        let mut v = vec![0.0_f32; self.dim];
        let lower = text.to_lowercase();
        for token in lower.split(|c: char| !c.is_alphanumeric()).filter(|t| t.len() > 1) {
            let h = fnv1a(token);
            // `dim` > 0 garanti par la fabrique ; l'indice est donc toujours valide.
            if let Some(slot) = v.get_mut((h % self.dim as u64) as usize) {
                *slot += if (h >> 63) == 0 { 1.0 } else { -1.0 };
            }
        }
        v
    }
}

#[async_trait]
impl Embedder for HashEmbedder {
    async fn embed(&self, texts: &[String]) -> RagResult<Vec<Vec<f32>>> {
        Ok(texts.iter().map(|t| self.vectorize(t)).collect())
    }
}

/// Construit un embedder à partir d'une spécification `fournisseur:modèle`
/// (`ollama:nomic-embed-text`, `openai:text-embedding-3-small`, `hash:256`).
pub struct EmbedderFactory {
    pub secrets: SecretStore,
    pub ollama_url: String,
    pub openai_url: String,
}

impl EmbedderFactory {
    pub fn new(secrets: SecretStore) -> Self {
        Self {
            secrets,
            ollama_url: "http://localhost:11434".into(),
            openai_url: "https://api.openai.com/v1".into(),
        }
    }

    pub async fn build(&self, spec: &str) -> RagResult<Arc<dyn Embedder>> {
        let (provider, model) = spec
            .split_once(':')
            .ok_or_else(|| RagError::Embedding(format!("invalid embedding spec '{spec}' (expected provider:model)")))?;
        match provider {
            "ollama" => Ok(Arc::new(OllamaEmbedder {
                http: reqwest::Client::new(),
                base_url: self.ollama_url.trim_end_matches('/').to_owned(),
                model: model.to_owned(),
            })),
            "openai" => Ok(Arc::new(OpenAiEmbedder {
                http: reqwest::Client::new(),
                base_url: self.openai_url.trim_end_matches('/').to_owned(),
                api_key: self.secrets.get(&llm_key("openai")).await?,
                model: model.to_owned(),
            })),
            "hash" => {
                let dim: usize = model.parse().map_err(|_| RagError::Embedding(format!("invalid dimension '{model}'")))?;
                if dim == 0 {
                    return Err(RagError::Embedding("dimension must be > 0".into()));
                }
                Ok(Arc::new(HashEmbedder { dim }))
            }
            other => Err(RagError::Embedding(format!("unknown embedding provider '{other}'"))),
        }
    }
}
