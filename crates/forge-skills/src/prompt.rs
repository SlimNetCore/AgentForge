//! Injection dynamique des skills dans le prompt système.

use forge_core::models::Skill;

use crate::manifest::SkillManifest;

/// Skills dont le manifeste est invalide : ignorés (avec un warning) plutôt que bloquants.
fn manifests(skills: &[Skill]) -> Vec<SkillManifest> {
    skills
        .iter()
        .filter_map(|s| match SkillManifest::parse(&s.content) {
            Ok(m) => Some(m),
            Err(e) => {
                tracing::warn!(skill = %s.name, error = %e, "skill ignored");
                None
            }
        })
        .collect()
}

/// Prompt de base de l'agent + section « Compétences » listant chaque skill actif.
pub fn compose_system_prompt(base: &str, skills: &[Skill]) -> String {
    let manifests = manifests(skills);
    if manifests.is_empty() {
        return base.to_owned();
    }
    let mut out = format!("{base}\n\n# Compétences disponibles\nApplique ces compétences lorsqu'elles sont pertinentes.\n");
    for m in manifests {
        out.push_str(&format!("\n## {}\n{}\n\n{}\n", m.name, m.description, m.body));
    }
    out
}

/// Union des outils déclarés par les skills ; `None` si aucun skill ne restreint les outils.
pub fn allowed_tools(skills: &[Skill]) -> Option<Vec<String>> {
    let mut all: Vec<String> = manifests(skills).into_iter().flat_map(|m| m.allowed_tools).collect();
    if all.is_empty() {
        return None;
    }
    all.sort();
    all.dedup();
    Some(all)
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use forge_core::models::{SkillOrigin, SkillStatus};

    use super::*;

    fn skill(content: &str) -> Skill {
        Skill {
            id: "1".into(),
            name: "s".into(),
            description: String::new(),
            content: content.into(),
            origin: SkillOrigin::Static,
            status: SkillStatus::Approved,
            agent_id: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn injects_valid_and_skips_invalid() {
        let good = skill("---\nname: a\ndescription: d\nallowed-tools: [git]\n---\ncorps");
        let bad = skill("pas de frontmatter");
        let p = compose_system_prompt("BASE", &[good.clone(), bad.clone()]);
        assert!(p.starts_with("BASE") && p.contains("## a") && p.contains("corps"));
        assert_eq!(allowed_tools(&[good, bad]), Some(vec!["git".into()]));
        assert_eq!(compose_system_prompt("BASE", &[]), "BASE");
    }
}
