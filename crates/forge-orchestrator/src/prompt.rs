//! Prompt système d'un agent : variables `{{…}}` des instructions, assemblage des sections, aperçu.

use forge_core::models::{Agent, LlmProvider};
use forge_db::Db;
use serde::Serialize;

use crate::nodes::NodeInput;

/// Variables utilisables dans les instructions d'un agent : (nom, description).
pub const VARIABLES: &[(&str, &str)] = &[
    ("date", "Date du jour de l'exécution (AAAA-MM-JJ)"),
    ("heure", "Heure de l'exécution (HH:MM)"),
    ("agent", "Nom de cet agent"),
    ("role", "Rôle de cet agent"),
    ("modele", "Modèle utilisé par cet agent"),
    ("pipeline", "Nom du pipeline en cours"),
    ("tache", "Consigne de la tâche, sans les sorties des agents précédents"),
    ("sortie", "Sortie de l'agent précédent (ou la tâche s'il n'y en a pas)"),
    ("sortie:Nom", "Sortie d'un agent précédent précis, par son nom"),
    ("sortie.champ", "Champ du JSON rendu par l'agent précédent (ex. sortie.client.nom)"),
    ("entree", "Tout ce que l'agent reçoit : tâche et sorties précédentes"),
];

/// Ce qui sert à résoudre les variables.
pub struct PromptContext<'a> {
    pub agent: &'a Agent,
    pub pipeline: Option<&'a str>,
    /// Consigne reçue ; `None` dans un aperçu sans exemple : ses variables sont alors montrées entre « ‹ › ».
    pub input: Option<&'a str>,
}

impl PromptContext<'_> {
    fn lookup(&self, key: &str) -> Option<String> {
        let now = chrono::Local::now();
        Some(match key {
            "date" => now.format("%Y-%m-%d").to_string(),
            "heure" => now.format("%H:%M").to_string(),
            "agent" => self.agent.name.clone(),
            "role" | "rôle" => self.agent.role.clone(),
            "modele" | "modèle" | "model" => self.agent.model.clone(),
            "pipeline" => self.pipeline.unwrap_or("").to_owned(),
            _ => match self.input {
                Some(input) => NodeInput::parse(input).lookup(key)?,
                None if is_input_key(key) => format!("‹{key}›"),
                None => return None,
            },
        })
    }
}

fn is_input_key(key: &str) -> bool {
    matches!(key, "entree" | "entrée" | "input" | "tache" | "tâche" | "task" | "sortie" | "output")
        || ["sortie:", "sortie.", "output."].iter().any(|p| key.strip_prefix(p).is_some_and(|rest| !rest.trim().is_empty()))
}

/// Remplace les variables connues des instructions. Une variable inconnue (ou sans valeur dans la consigne
/// reçue) est laissée telle quelle : des instructions peuvent citer « {{ » pour une autre raison, et un
/// agent doit démarrer même si un champ manque. Rend aussi la liste des variables non résolues.
pub fn render(template: &str, ctx: &PromptContext<'_>) -> (String, Vec<String>) {
    let mut out = String::with_capacity(template.len());
    let mut unknown = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return (out, unknown);
        };
        let key = after[..end].trim();
        match ctx.lookup(key) {
            Some(value) => out.push_str(&value),
            None => {
                out.push_str(&rest[start..start + 2 + end + 2]);
                if !unknown.iter().any(|k| k == key) {
                    unknown.push(key.to_owned());
                }
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    (out, unknown)
}

/// Bloc « Mémoire » ajouté au prompt : notes de l'agent, puis notes partagées du pipeline (auteur, note).
pub fn memory_block(notes: &[String], shared: &[(String, String)], max_notes: usize, max_chars: usize) -> String {
    let mut out = String::new();
    if !notes.is_empty() {
        out.push_str("\n\n# Mémoire\nFaits que tu as retenus lors d'exécutions précédentes :\n");
        for n in &notes[notes.len().saturating_sub(max_notes)..] {
            if out.len() + n.len() > max_chars {
                break;
            }
            out.push_str(&format!("- {n}\n"));
        }
    }
    if !shared.is_empty() {
        let mut block = String::from("\n\n# Mémoire partagée du pipeline\nFaits notés par l'équipe (agents ou utilisateur) lors de cette exécution ou des précédentes :\n");
        for (author, n) in &shared[shared.len().saturating_sub(max_notes)..] {
            if block.len() + n.len() > max_chars {
                break;
            }
            block.push_str(&format!("- [{author}] {n}\n"));
        }
        out.push_str(&block);
    }
    out
}

/// Les trois morceaux du prompt de base, dans l'ordre où ils sont envoyés (avant les skills).
pub struct PromptPieces {
    /// « Tu es Nom (Rôle). » suivi des instructions, variables remplacées.
    pub identity: String,
    /// Règles ajoutées par la plateforme selon les réglages de l'agent.
    pub rules: String,
    pub memory: String,
}

impl PromptPieces {
    pub fn new(agent: &Agent, instructions: &str, rules: String, memory: String) -> Self {
        Self { identity: format!("Tu es {} ({}).\n{instructions}", agent.name, agent.role), rules, memory }
    }

    pub fn base(&self) -> String {
        format!("{}\n\n{}{}", self.identity, self.rules, self.memory)
    }
}

#[derive(Debug, Serialize)]
pub struct PromptSection {
    pub key: &'static str,
    pub title: &'static str,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct PromptVariable {
    pub name: &'static str,
    pub description: &'static str,
}

/// Prompt système tel qu'il serait envoyé, découpé par origine.
#[derive(Debug, Serialize)]
pub struct PromptPreview {
    pub sections: Vec<PromptSection>,
    /// Variables écrites dans les instructions mais non résolues.
    pub unknown: Vec<String>,
    pub variables: Vec<PromptVariable>,
}

pub fn variables() -> Vec<PromptVariable> {
    VARIABLES.iter().map(|(name, description)| PromptVariable { name, description }).collect()
}

/// Aperçu du prompt système de `agent` (brouillon compris), hors exécution : mêmes morceaux que
/// [`crate::LlmAgentExecutor`], avec la mémoire et les skills enregistrés pour cet agent.
pub async fn preview(db: &Db, agent: &Agent, pipeline_id: Option<&str>, input: Option<&str>, human: bool) -> PromptPreview {
    let opts = if agent.id.is_empty() { Default::default() } else { db.agent_options(&agent.id).await.unwrap_or_default() };
    let pipeline = match pipeline_id {
        Some(id) => db.get_pipeline(id).await.ok(),
        None => None,
    };
    let can_decide = agent.provider != LlmProvider::Ollama;
    let saved = !agent.id.is_empty() && db.get_agent(&agent.id).await.is_ok();
    let can_remember = can_decide && saved;
    let can_share = can_decide && pipeline.is_some();
    let mut delegates = false;
    for id in opts.delegates.iter().filter(|id| **id != agent.id) {
        delegates |= db.get_agent(id).await.is_ok();
    }
    let rules = crate::executor::platform_rules(can_decide, can_remember, can_share, can_decide && delegates, can_decide && human && opts.ask_user);

    let notes: Vec<String> = if saved { db.list_memories(&agent.id).await.unwrap_or_default().into_iter().map(|n| n.content).collect() } else { Vec::new() };
    let shared: Vec<(String, String)> = match &pipeline {
        Some(p) => db.list_pipeline_memories(&p.id).await.unwrap_or_default().into_iter().map(|n| (n.author, n.content)).collect(),
        None => Vec::new(),
    };
    let memory = crate::executor::memory_text(&notes, &shared);

    let ctx = PromptContext { agent, pipeline: pipeline.as_ref().map(|p| p.name.as_str()), input };
    let (instructions, unknown) = render(&agent.system_prompt, &ctx);
    let pieces = PromptPieces::new(agent, &instructions, rules, memory);
    let skills = if agent.id.is_empty() { Vec::new() } else { db.skills_for_agent(&agent.id).await.unwrap_or_default() };
    let skills_text = forge_skills::compose_system_prompt("", &skills);

    let mut sections = vec![
        PromptSection { key: "instructions", title: "Identité et instructions", text: pieces.identity.clone() },
        PromptSection { key: "rules", title: "Règles ajoutées par la plateforme", text: pieces.rules.trim().to_owned() },
        PromptSection { key: "memory", title: "Mémoire", text: pieces.memory.trim().to_owned() },
        PromptSection { key: "skills", title: "Skills", text: skills_text.trim().to_owned() },
    ];
    sections.retain(|s| !s.text.is_empty());
    PromptPreview { sections, unknown, variables: variables() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent() -> Agent {
        let now = chrono::Utc::now();
        Agent { version: 1,
            id: String::new(),
            name: "Alice".into(),
            role: "Analyste".into(),
            system_prompt: String::new(),
            provider: LlmProvider::Anthropic,
            model: "claude-sonnet-5-5".into(),
            temperature: 0.2,
            max_iterations: 10,
            pos_x: 0.0,
            pos_y: 0.0,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn known_variables_are_replaced_and_unknown_ones_kept() {
        let a = agent();
        let ctx = PromptContext { agent: &a, pipeline: Some("Jira vers PR"), input: Some("# Tâche\nFacturer Durand") };
        let (text, unknown) = render("{{agent}} ({{ role }}) sur {{pipeline}} : {{tache}} / {{inconnu}} / {{ouvert", &ctx);
        assert_eq!(text, "Alice (Analyste) sur Jira vers PR : Facturer Durand / {{inconnu}} / {{ouvert");
        assert_eq!(unknown, vec!["inconnu"]);
    }

    #[test]
    fn without_sample_input_the_input_variables_are_shown_as_placeholders() {
        let a = agent();
        let ctx = PromptContext { agent: &a, pipeline: None, input: None };
        let (text, unknown) = render("{{tache}} {{sortie.client.nom}} {{sortie:Alice}} {{sortie.}}", &ctx);
        assert_eq!(text, "‹tache› ‹sortie.client.nom› ‹sortie:Alice› {{sortie.}}");
        assert_eq!(unknown, vec!["sortie."]);
    }

    #[test]
    fn a_field_missing_from_the_received_input_stays_visible() {
        let a = agent();
        let ctx = PromptContext { agent: &a, pipeline: None, input: Some("# Tâche\nBonjour") };
        let (text, unknown) = render("{{sortie.total}}", &ctx);
        assert_eq!(text, "{{sortie.total}}");
        assert_eq!(unknown, vec!["sortie.total"]);
    }

    #[test]
    fn memory_block_lists_own_then_shared_notes() {
        let block = memory_block(&["a".into(), "b".into()], &[("Bob".into(), "c".into())], 1, 6000);
        assert!(!block.contains("- a\n") && block.contains("- b\n") && block.contains("- [Bob] c\n"));
        assert!(memory_block(&[], &[], 40, 6000).is_empty());
    }
}
