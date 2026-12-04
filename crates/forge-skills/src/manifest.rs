//! Format SKILL.md : frontmatter YAML (`name`, `description`, `allowed-tools`) + instructions Markdown.

use serde::{Deserialize, Serialize};

use crate::error::{SkillError, SkillResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Frontmatter {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default, rename = "allowed-tools", deserialize_with = "tool_list")]
    allowed_tools: Vec<String>,
}

/// `allowed-tools` : liste YAML ou chaîne séparée par des espaces / virgules (format des autres outils).
fn tool_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Tools {
        List(Vec<String>),
        Text(String),
    }
    Ok(match Option::<Tools>::deserialize(d)? {
        None => Vec::new(),
        Some(Tools::List(l)) => l,
        Some(Tools::Text(t)) => t.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(str::to_owned).collect(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillManifest {
    pub name: String,
    pub description: String,
    /// Outils autorisés ; vide = aucune restriction déclarée.
    pub allowed_tools: Vec<String>,
    /// Instructions et contraintes (corps Markdown).
    pub body: String,
}

impl SkillManifest {
    pub fn parse(content: &str) -> SkillResult<Self> {
        let rest = content
            .trim_start()
            .strip_prefix("---")
            .ok_or_else(|| SkillError::Manifest("missing frontmatter".into()))?;
        let (yaml, body) = rest
            .split_once("\n---")
            .ok_or_else(|| SkillError::Manifest("unterminated frontmatter".into()))?;
        let fm: Frontmatter = serde_yaml_ng::from_str(yaml).map_err(|e| SkillError::Manifest(e.to_string()))?;
        if fm.name.trim().is_empty() {
            return Err(SkillError::Manifest("empty name".into()));
        }
        Ok(Self {
            name: fm.name,
            description: fm.description,
            allowed_tools: fm.allowed_tools,
            body: body.trim().to_owned(),
        })
    }

    pub fn render(&self) -> SkillResult<String> {
        let fm = Frontmatter {
            name: self.name.clone(),
            description: self.description.clone(),
            allowed_tools: self.allowed_tools.clone(),
        };
        let yaml = serde_yaml_ng::to_string(&fm).map_err(|e| SkillError::Manifest(e.to_string()))?;
        Ok(format!("---\n{}---\n\n{}\n", yaml, self.body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let m = SkillManifest {
            name: "review_rust".into(),
            description: "Revue de code Rust".into(),
            allowed_tools: vec!["read_file".into()],
            body: "# Étapes\n1. Lire le diff".into(),
        };
        let parsed = SkillManifest::parse(&m.render().unwrap_or_default());
        assert_eq!(parsed.ok(), Some(m));
    }

    #[test]
    fn rejects_missing_frontmatter() {
        assert!(SkillManifest::parse("# juste du texte").is_err());
    }
}
