//! Client Confluence Cloud : lecture des pages d'un espace (pour l'ingestion RAG).

use reqwest::Client;
use serde_json::Value;

use crate::error::ConnectorResult;
use crate::http::{send_json, str_field};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfluencePage {
    pub id: String,
    pub title: String,
    /// Texte brut (le format « storage » XHTML est converti).
    pub text: String,
    pub url: String,
}

pub struct ConfluenceClient {
    http: Client,
    base_url: String,
    email: String,
    api_token: String,
}

impl ConfluenceClient {
    /// `base_url` : racine du site, ex. `https://monentreprise.atlassian.net`.
    pub fn new(base_url: &str, email: &str, api_token: &str) -> Self {
        Self {
            http: Client::new(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            email: email.to_owned(),
            api_token: api_token.to_owned(),
        }
    }

    /// Toutes les pages d'un espace (pagination automatique).
    pub async fn list_pages(&self, space_key: &str) -> ConnectorResult<Vec<ConfluencePage>> {
        const LIMIT: usize = 50;
        let mut pages = Vec::new();
        let mut start = 0;
        loop {
            let rb = self
                .http
                .get(format!("{}/wiki/rest/api/content", self.base_url))
                .basic_auth(&self.email, Some(&self.api_token))
                .query(&[
                    ("spaceKey", space_key),
                    ("type", "page"),
                    ("expand", "body.storage"),
                    ("limit", &LIMIT.to_string()),
                    ("start", &start.to_string()),
                ]);
            let v = send_json(rb).await?;
            let results = v.get("results").and_then(Value::as_array).cloned().unwrap_or_default();
            for r in &results {
                let webui = r.pointer("/_links/webui").and_then(Value::as_str).unwrap_or_default();
                pages.push(ConfluencePage {
                    id: str_field(r, "/id")?,
                    title: str_field(r, "/title")?,
                    text: html_to_text(r.pointer("/body/storage/value").and_then(Value::as_str).unwrap_or_default()),
                    url: format!("{}/wiki{webui}", self.base_url),
                });
            }
            if results.len() < LIMIT {
                return Ok(pages);
            }
            start += results.len();
        }
    }
}

/// Conversion minimale XHTML -> texte : balises supprimées, blocs séparés par des sauts de ligne.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.chars();
    while let Some(c) = chars.next() {
        if c != '<' {
            out.push(c);
            continue;
        }
        let mut tag = String::new();
        for t in chars.by_ref() {
            if t == '>' {
                break;
            }
            tag.push(t);
        }
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default().to_ascii_lowercase();
        let block = matches!(name.as_str(), "p" | "br" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "div" | "pre");
        if block && !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tags_and_keeps_blocks() {
        let t = html_to_text("<h1>Titre</h1><p>Un &amp; deux</p><ul><li>a</li><li>b</li></ul>");
        assert_eq!(t.lines().collect::<Vec<_>>(), vec!["Titre", "Un & deux", "a", "b"]);
    }
}
