//! Outils web des agents : lecture d'une page (`web_fetch`) et recherche (`web_search`, API Brave).
//!
//! `web_fetch` refuse les adresses locales et privées : un agent ne doit pas pouvoir interroger
//! les services de la machine ou du réseau interne à partir d'une URL trouvée dans une page.

use std::net::IpAddr;
use std::time::Duration;

use forge_core::runtime::ToolRegistry;
use serde_json::{json, Value};

use crate::tools::{arg, err, s, tool};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_CHARS: usize = 60_000;
const BRAVE_URL: &str = "https://api.search.brave.com/res/v1/web/search";

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local() || v.is_unspecified() || v.is_broadcast() || v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]),
        IpAddr::V6(v) => v.is_loopback() || v.is_unspecified() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80 || v.to_ipv4_mapped().is_some_and(|m| is_private(IpAddr::V4(m))),
    }
}

/// Vérifie que l'URL est en http(s) et que son hôte ne désigne pas une adresse locale ou privée.
async fn check_public(url: &reqwest::Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("seules les adresses http et https sont autorisées".into());
    }
    let host = url.host_str().ok_or("adresse sans nom d'hôte")?;
    let port = url.port_or_known_default().unwrap_or(443);
    let addrs: Vec<_> = tokio::net::lookup_host((host, port)).await.map_err(|e| format!("hôte introuvable : {e}"))?.collect();
    if addrs.is_empty() || addrs.iter().any(|a| is_private(a.ip())) {
        return Err(format!("accès refusé : « {host} » désigne une adresse locale ou privée"));
    }
    Ok(())
}

/// Texte lisible d'une page HTML : scripts et styles retirés, balises supprimées, espaces resserrés.
pub fn html_to_text(html: &str) -> String {
    // Minuscules ASCII uniquement : les positions d'octets restent alignées avec `html`.
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() / 2);
    let mut i = 0;
    let bytes = html.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Blocs sans contenu lisible : on saute jusqu'à leur balise fermante.
            let skipped = ["script", "style", "noscript", "svg", "head"].iter().find_map(|tag| {
                lower[i..].starts_with(&format!("<{tag}")).then(|| lower[i..].find(&format!("</{tag}")).map(|end| i + end))
            });
            if let Some(Some(end)) = skipped {
                i = end;
            }
            let close = html[i..].find('>').map_or(bytes.len(), |p| i + p + 1);
            let tag = &lower[i..close];
            if ["<p", "</p", "<br", "<div", "</div", "<li", "<h", "</h", "<tr", "</tr"].iter().any(|t| tag.starts_with(t)) {
                out.push('\n');
            }
            i = close;
        } else {
            let next = html[i..].find('<').map_or(bytes.len(), |p| i + p);
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    let mut text = String::new();
    let mut blank = 0;
    for line in decoded.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")) {
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        text.push_str(&line);
        text.push('\n');
    }
    text.trim().to_owned()
}

async fn fetch(url: &str) -> Result<String, String> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|e| format!("adresse invalide : {e}"))?;
    check_public(&parsed).await?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .user_agent("AgentForge/0.1 (agent web_fetch)")
        .build()
        .map_err(err)?;
    let resp = client.get(parsed).send().await.map_err(err)?;
    // Une redirection peut mener ailleurs : l'adresse finale est contrôlée aussi.
    check_public(resp.url()).await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("la page a répondu HTTP {status}"));
    }
    let kind = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    if !(kind.is_empty() || kind.contains("text") || kind.contains("json") || kind.contains("xml")) {
        return Err(format!("contenu non textuel ({kind}) : seules les pages et fichiers texte sont lisibles"));
    }
    let bytes = resp.bytes().await.map_err(err)?;
    if bytes.len() > MAX_BYTES {
        return Err(format!("page trop volumineuse ({} Ko)", bytes.len() / 1024));
    }
    let raw = String::from_utf8_lossy(&bytes);
    let text = if kind.contains("html") || raw.trim_start().starts_with('<') { html_to_text(&raw) } else { raw.into_owned() };
    let total = text.chars().count();
    Ok(if total > MAX_CHARS { format!("{}\n\n[… tronqué : {MAX_CHARS} caractères sur {total}]", text.chars().take(MAX_CHARS).collect::<String>()) } else { text })
}

async fn search(key: &str, query: &str, count: u64) -> Result<String, String> {
    let resp = reqwest::Client::new()
        .get(BRAVE_URL)
        .query(&[("q", query), ("count", &count.clamp(1, 20).to_string())])
        .header("X-Subscription-Token", key)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(err)?;
    let status = resp.status();
    let body = resp.text().await.map_err(err)?;
    if !status.is_success() {
        return Err(format!("la recherche a échoué (HTTP {status}) : {}", body.chars().take(300).collect::<String>()));
    }
    let v: Value = serde_json::from_str(&body).map_err(err)?;
    let results = v["web"]["results"].as_array().cloned().unwrap_or_default();
    if results.is_empty() {
        return Ok("Aucun résultat.".into());
    }
    Ok(results
        .iter()
        .enumerate()
        .map(|(i, r)| {
            format!(
                "{}. {}\n   {}\n   {}",
                i + 1,
                r["title"].as_str().unwrap_or_default(),
                r["url"].as_str().unwrap_or_default(),
                html_to_text(r["description"].as_str().unwrap_or_default())
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Enregistre `web_fetch`, et `web_search` si une clé Brave Search est fournie.
pub fn register_web(reg: &mut ToolRegistry, brave_key: Option<String>) {
    reg.register(tool(
        "web_fetch",
        "Lit une page web publique et renvoie son texte. À utiliser pour consulter une documentation ou une source citée. \
         Les adresses locales ou privées sont refusées.",
        json!({"url": s("adresse complète, commençant par http:// ou https://")}),
        &["url"],
        |a: Value| async move { fetch(&arg(&a, "url")?).await },
    ));
    if let Some(key) = brave_key.filter(|k| !k.trim().is_empty()) {
        reg.register(tool(
            "web_search",
            "Recherche sur le web et renvoie une liste de résultats (titre, adresse, extrait). Lis ensuite les pages utiles avec `web_fetch`.",
            json!({"query": s("requête de recherche"), "count": json!({"type": "integer", "description": "nombre de résultats (1 à 20, défaut 8)"})}),
            &["query"],
            move |a: Value| {
                let key = key.clone();
                async move { search(&key, &arg(&a, "query")?, a.get("count").and_then(Value::as_u64).unwrap_or(8)).await }
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_is_reduced_to_readable_text() {
        let html = "<html><head><title>x</title><style>p{color:red}</style></head><body><h1>Titre</h1><script>alert(1)</script><p>Un &amp; deux&nbsp;!</p><ul><li>a</li><li>b</li></ul></body></html>";
        assert_eq!(html_to_text(html), "Titre\n\nUn & deux !\n\na\nb");
    }

    #[tokio::test]
    async fn local_and_private_addresses_are_refused() {
        for url in ["http://127.0.0.1:4517/hook/x", "http://localhost/", "http://192.168.1.1/", "http://10.0.0.5/", "http://[::1]/", "file:///c:/secret.txt", "ftp://example.com/"] {
            assert!(fetch(url).await.is_err(), "{url} aurait dû être refusée");
        }
        assert!(is_private("169.254.169.254".parse().unwrap_or(IpAddr::from([0, 0, 0, 0]))));
        assert!(!is_private("93.184.216.34".parse().unwrap_or(IpAddr::from([0, 0, 0, 0]))));
    }
}
