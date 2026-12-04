//! Auto-apprentissage : distillation d'une trace d'exécution réussie en nouveau skill.

use std::path::Path;

use chrono::Utc;
use forge_core::llm::{ChatMessage, ChatRequest, LlmClient};
use forge_core::models::{Skill, SkillOrigin, SkillStatus};
use forge_core::runtime::{AgentEvent, RunOutcome};
use forge_db::Db;
use serde::Deserialize;

use crate::error::SkillResult;
use crate::manifest::SkillManifest;

/// Nombre minimal d'appels d'outils pour considérer une tâche « complexe ».
const MIN_TOOL_CALLS: usize = 3;

const DISTILL_PROMPT: &str = "Tu analyses la trace d'exécution d'un agent qui vient de réussir une tâche. \
Détermine si elle contient un pattern RÉUTILISABLE (méthode, checklist, enchaînement d'outils) \
qui servirait pour des tâches similaires, indépendamment des détails spécifiques de cette tâche. \
Réponds UNIQUEMENT par un objet JSON : \
{\"reusable\": bool, \"name\": \"slug_court\", \"description\": \"une phrase\", \
\"allowed_tools\": [\"...\"], \"instructions\": \"markdown : étapes et contraintes\"}. \
Si rien n'est réutilisable : {\"reusable\": false}.";

#[derive(Debug, Deserialize)]
struct Distilled {
    #[serde(default)]
    reusable: bool,
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    allowed_tools: Vec<String>,
    #[serde(default)]
    instructions: String,
}

pub struct SkillLearner<'a> {
    pub llm: &'a dyn LlmClient,
    pub model: String,
}

impl SkillLearner<'_> {
    /// Analyse la trace ; renvoie un manifeste si un pattern réutilisable est détecté.
    pub async fn distill(&self, task: &str, outcome: &RunOutcome) -> SkillResult<Option<SkillManifest>> {
        let tool_calls = outcome.trace.iter().filter(|e| matches!(e, AgentEvent::ToolCall { .. })).count();
        if !outcome.completed || tool_calls < MIN_TOOL_CALLS {
            return Ok(None);
        }

        let trace = serde_json::to_string_pretty(&outcome.trace).unwrap_or_default();
        let resp = self
            .llm
            .chat(ChatRequest {
                model: self.model.clone(),
                temperature: 0.0,
                tools: vec![],
                messages: vec![
                    ChatMessage::system(DISTILL_PROMPT),
                    ChatMessage::user(format!("Tâche : {task}\n\nTrace :\n{trace}")),
                ],
            })
            .await?;

        let Some(d) = extract_json(&resp.content) else {
            tracing::debug!("skill distillation: no parsable JSON");
            return Ok(None);
        };
        let slug = slugify(&d.name);
        if !d.reusable || slug.is_empty() || d.instructions.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(SkillManifest {
            name: format!("learned_skill_{slug}"),
            description: d.description,
            allowed_tools: d.allowed_tools,
            body: d.instructions,
        }))
    }

    /// Enregistre le skill (en attente de validation, ou approuvé si `auto_approve`)
    /// et écrit `learned_skill_<nom>.md` dans `dir` si fourni.
    pub async fn persist(
        db: &Db,
        agent_id: &str,
        manifest: &SkillManifest,
        auto_approve: bool,
        dir: Option<&Path>,
    ) -> SkillResult<Skill> {
        let content = manifest.render()?;
        if let Some(dir) = dir {
            tokio::fs::create_dir_all(dir).await?;
            tokio::fs::write(dir.join(format!("{}.md", manifest.name)), &content).await?;
        }
        let skill = db
            .create_skill(&Skill {
                id: String::new(),
                name: manifest.name.clone(),
                description: manifest.description.clone(),
                content,
                origin: SkillOrigin::Learned,
                status: if auto_approve { SkillStatus::Approved } else { SkillStatus::Pending },
                agent_id: Some(agent_id.to_owned()),
                created_at: Utc::now(),
            })
            .await?;
        Ok(skill)
    }
}

/// Extrait le premier objet JSON d'une réponse (tolère le texte ou les fences autour).
fn extract_json(text: &str) -> Option<Distilled> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str(text.get(start..=end)?).ok()
}

fn slugify(s: &str) -> String {
    let slug: String = s
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    slug.split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_and_json_extraction() {
        assert_eq!(slugify(" Revue Rust: sécurité! "), "revue_rust_s_curit");
        let d = extract_json("```json\n{\"reusable\": true, \"name\": \"x\", \"instructions\": \"i\"}\n```");
        assert!(d.is_some_and(|d| d.reusable));
        assert!(extract_json("pas de json").is_none());
    }
}
