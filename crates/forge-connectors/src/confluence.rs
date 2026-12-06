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
            base_url: normalize_base(base_url),
            email: email.to_owned(),
            api_token: api_token.to_owned(),
        }
    }

    /// Vérifie l'adresse, l'e-mail et le jeton ; renvoie le nombre d'espaces visibles.
    pub async fn ping(&self) -> ConnectorResult<usize> {
        let rb = self
            .http
            .get(format!("{}/wiki/rest/api/space", self.base_url))
            .basic_auth(&self.email, Some(&self.api_token))
            .query(&[("limit", "50")]);
        let v = send_json(rb).await?;
        Ok(v.get("results").and_then(Value::as_array).map_or(0, Vec::len))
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

/// Racine du site : on tolère une adresse saisie avec le suffixe `/wiki` (ajouté ensuite par le client).
fn normalize_base(base_url: &str) -> String {
    let b = base_url.trim().trim_end_matches('/');
    b.strip_suffix("/wiki").unwrap_or(b).to_owned()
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
    fn the_wiki_suffix_is_tolerated_in_the_site_address() {
        assert_eq!(normalize_base("https://acme.atlassian.net/wiki/"), "https://acme.atlassian.net");
        assert_eq!(normalize_base("https://acme.atlassian.net"), "https://acme.atlassian.net");
    }

    #[test]
    fn strips_tags_and_keeps_blocks() {
        let t = html_to_text("<h1>Titre</h1><p>Un &amp; deux</p><ul><li>a</li><li>b</li></ul>");
        assert_eq!(t.lines().collect::<Vec<_>>(), vec!["Titre", "Un & deux", "a", "b"]);
    }
}
