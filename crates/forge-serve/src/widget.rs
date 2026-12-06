//! Intégration du chat dans les applications d'une entreprise : clé de widget, origines autorisées,
//! script `widget.js` (bulle flottante) et page `/embed` (iframe).

use axum::http::{HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};

/// Réglages du widget, dans le bloc `widget` de `agentforge-app.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WidgetConfig {
    /// Clé publique du widget (en-tête `X-Widget-Key`). Elle n'ouvre que le chat : jamais la recherche brute ni la réindexation.
    #[serde(default)]
    pub key: Option<String>,
    /// Origines (`https://intranet.exemple.fr`) autorisées à intégrer le chat ou à appeler l'API depuis un navigateur.
    #[serde(default)]
    pub origins: Vec<String>,
    /// Titre de la bulle et de l'en-tête ; vide : nom de l'application.
    #[serde(default)]
    pub title: String,
    /// Couleur d'accent CSS (`#2f5fd0`) ; vide : couleur par défaut.
    #[serde(default)]
    pub accent: String,
    /// Message d'accueil ; vide : celui de l'application.
    #[serde(default)]
    pub greeting: String,
    /// `right` (défaut) ou `left`.
    #[serde(default)]
    pub position: String,
}

impl WidgetConfig {
    pub(crate) fn normalized(mut self) -> Self {
        self.key = self.key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty());
        self.origins = self.origins.iter().map(|o| clean_origin(o)).filter(|o| !o.is_empty()).collect();
        self
    }

    /// Partie publique, lue par la page de chat.
    pub(crate) fn public(&self) -> serde_json::Value {
        // La couleur est filtrée : elle finit dans une feuille de style.
        let accent = if self.accent.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '#' | '(' | ')' | ',' | '.' | '%' | ' ')) { self.accent.trim() } else { "" };
        serde_json::json!({
            "title": self.title.trim(),
            "accent": accent,
            "greeting": self.greeting.trim(),
            "position": if self.position.trim().eq_ignore_ascii_case("left") { "left" } else { "right" },
        })
    }
}

/// `https://a.fr/` → `https://a.fr` (sans barre finale, sans espace).
fn clean_origin(o: &str) -> String {
    o.trim().trim_end_matches('/').to_owned()
}

/// L'origine d'une requête est-elle celle du serveur lui-même (même hôte) ou une origine déclarée ?
pub(crate) fn origin_allowed(origin: &str, host: Option<&str>, allowed: &[String]) -> bool {
    let origin = clean_origin(origin);
    if allowed.iter().any(|a| a.eq_ignore_ascii_case(&origin)) {
        return true;
    }
    let authority = origin.split_once("://").map_or("", |(_, rest)| rest);
    host.is_some_and(|h| !h.is_empty() && h.eq_ignore_ascii_case(authority))
}

/// Chemins ouverts à la clé de widget (le reste exige la clé d'API).
pub(crate) fn widget_path(path: &str) -> bool {
    matches!(path, "/api/info" | "/api/agents" | "/api/chat" | "/api/chat/stream") || (path.starts_with("/api/agents/") && path.ends_with("/files"))
}

/// En-tête `Content-Security-Policy` d'une page qui peut être mise en iframe par les origines déclarées.
pub(crate) fn frame_policy(origins: &[String]) -> HeaderValue {
    let mut policy = String::from("frame-ancestors 'self'");
    for o in origins {
        // Une origine ne contient ni espace ni point-virgule : on écarte ce qui permettrait d'injecter une directive.
        if !o.contains([' ', ';', ',', '\'', '"']) {
            policy.push(' ');
            policy.push_str(o);
        }
    }
    HeaderValue::from_str(&policy).unwrap_or_else(|_| HeaderValue::from_static("frame-ancestors 'self'"))
}

pub(crate) fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim)
}

/// Script d'intégration : `<script src="…/widget.js" data-key="…"></script>` ajoute la bulle de chat à la page.
pub(crate) fn script(public: &serde_json::Value) -> String {
    // `<` est échappé : la configuration ne doit pas pouvoir fermer la balise script.
    let config = public.to_string().replace('<', "\\u003c");
    include_str!("../assets/widget.js").replace("/*CONFIG*/{}", &config)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn origin_rules() {
        let allowed = vec!["https://intranet.exemple.fr".to_owned()];
        assert!(origin_allowed("https://intranet.exemple.fr/", Some("localhost:8787"), &allowed));
        assert!(origin_allowed("http://localhost:8787", Some("localhost:8787"), &allowed));
        assert!(!origin_allowed("https://pirate.example", Some("localhost:8787"), &allowed));
        assert!(!origin_allowed("https://pirate.example", None, &[]));
    }

    #[test]
    fn frame_policy_ignores_injection() {
        let p = frame_policy(&["https://a.fr".into(), "https://b.fr; script-src *".into()]);
        assert_eq!(p.to_str().unwrap(), "frame-ancestors 'self' https://a.fr");
    }

    #[test]
    fn only_chat_paths_are_open_to_the_widget_key() {
        for p in ["/api/chat", "/api/chat/stream", "/api/agents", "/api/info", "/api/agents/abc/files"] {
            assert!(widget_path(p), "{p}");
        }
        for p in ["/api/search", "/api/knowledge", "/api/knowledge/x/index", "/api/agents/abc"] {
            assert!(!widget_path(p), "{p}");
        }
    }
}
