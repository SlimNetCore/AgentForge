//! Export d'un ou plusieurs pipelines vers les formats natifs des outils de codage agentiques :
//! Claude Code (`.claude/`), GitHub Copilot (`.github/`) et OpenCode (`.opencode/`).
//!
//! Chaque agent devient un sous-agent, chaque skill un `SKILL.md`, chaque pipeline une
//! commande / un prompt qui décrit l'enchaînement (délégation, parallèle, boucle de revue).
//! Les noms d'outils AgentForge sont traduits vers le vocabulaire de l'outil cible.

use std::collections::{BTreeSet, HashMap, HashSet};

use forge_core::models::{Agent, EdgeKind, LlmProvider, Pipeline, PipelineEdge, Skill};
use serde::{Deserialize, Serialize};

use crate::manifest::SkillManifest;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportTarget {
    Claude,
    Copilot,
    Opencode,
}

#[derive(Debug, Clone)]
pub struct ExportAgent {
    pub agent: Agent,
    pub skills: Vec<Skill>,
}

#[derive(Debug, Clone)]
pub struct ExportPipeline {
    pub pipeline: Pipeline,
    /// Agents du pipeline (avec leurs skills approuvés).
    pub agents: Vec<ExportAgent>,
    pub edges: Vec<PipelineEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExportFile {
    /// Chemin relatif à la racine du projet cible (séparateur `/`).
    pub path: String,
    pub content: String,
}

/// Catégorie abstraite d'un outil AgentForge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Capability {
    Read,
    Edit,
    Execute,
}

fn capability(tool: &str) -> Option<Capability> {
    match tool {
        "fs_read" | "fs_list" => Some(Capability::Read),
        "fs_write" => Some(Capability::Edit),
        // Git, tests, tickets et MR passent par le shell dans les outils cibles (git, gh, glab, CLI Jira…).
        t if t.starts_with("git_") || t.starts_with("issue_") || t.starts_with("pr_") || t == "run_tests" => {
            Some(Capability::Execute)
        }
        _ => None,
    }
}

/// Vrai si `tool` est un outil AgentForge connu (utilisé par l'import).
pub(crate) fn is_agentforge_tool(tool: &str) -> bool {
    capability(tool).is_some()
}

impl ExportTarget {
    fn tool_names(self, cap: Capability) -> &'static [&'static str] {
        match (self, cap) {
            (Self::Claude, Capability::Read) => &["Read", "Glob", "Grep"],
            (Self::Claude, Capability::Edit) => &["Write", "Edit"],
            (Self::Claude, Capability::Execute) => &["Bash"],
            (Self::Copilot, Capability::Read) => &["read", "search"],
            (Self::Copilot, Capability::Edit) => &["edit"],
            (Self::Copilot, Capability::Execute) => &["execute"],
            // OpenCode gère les droits par permissions, pas par liste d'outils.
            (Self::Opencode, _) => &[],
        }
    }

    fn model(self, agent: &Agent) -> Option<String> {
        match self {
            // Claude Code accepte un identifiant complet ; il ne connaît que les modèles Anthropic.
            Self::Claude => (agent.provider == LlmProvider::Anthropic).then(|| agent.model.clone()),
            // Les noms de modèles Copilot diffèrent de ceux des API : on laisse le défaut de l'outil.
            Self::Copilot => None,
            Self::Opencode => Some(format!("{}/{}", agent.provider.as_str(), agent.model)),
        }
    }
}

/// Outils déclarés par les skills d'un agent ; `None` = aucune restriction déclarée.
fn declared_capabilities(skills: &[Skill]) -> Option<BTreeSet<Capability>> {
    let mut caps = BTreeSet::new();
    let mut any = false;
    for s in skills {
        if let Ok(m) = SkillManifest::parse(&s.content) {
            for t in &m.allowed_tools {
                any = true;
                if let Some(c) = capability(t) {
                    caps.insert(c);
                }
            }
        }
    }
    any.then_some(caps)
}

/// `Alice – Raffineur` → `alice-raffineur` (ASCII, minuscules, tirets).
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = match c {
            'à' | 'â' | 'ä' | 'À' | 'Â' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' | 'Ç' => 'c',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "item".into() } else { out }
}

/// Chaîne YAML entre guillemets (un littéral JSON est un scalaire YAML valide).
fn q(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn first_line(s: &str) -> String {
    s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(160).collect()
}

/// Attribue un nom de fichier unique à chaque identifiant.
struct Names {
    by_id: HashMap<String, String>,
    used: HashSet<String>,
}

impl Names {
    fn new() -> Self {
        Self { by_id: HashMap::new(), used: HashSet::new() }
    }

    fn get(&mut self, id: &str, wanted: &str) -> String {
        if let Some(n) = self.by_id.get(id) {
            return n.clone();
        }
        let base = slug(wanted);
        let mut name = base.clone();
        let mut i = 2;
        while !self.used.insert(name.clone()) {
            name = format!("{base}-{i}");
            i += 1;
        }
        self.by_id.insert(id.to_owned(), name.clone());
        name
    }
}

fn invoke_phrase(target: ExportTarget, agent_slug: &str) -> String {
    match target {
        ExportTarget::Claude => format!("délègue à l'agent `{agent_slug}` (outil Agent / sous-agent)"),
        ExportTarget::Copilot => format!("délègue à l'agent `{agent_slug}` (sous-agent personnalisé)"),
        ExportTarget::Opencode => format!("invoque le sous-agent `@{agent_slug}`"),
    }
}

/// Décrit l'enchaînement du pipeline à partir de ses arêtes.
fn workflow(target: ExportTarget, p: &ExportPipeline, names: &HashMap<String, String>) -> String {
    let label = |id: &str| p.agents.iter().find(|a| a.agent.id == id).map(|a| (a.agent.name.clone(), a.agent.role.clone()));
    let slug_of = |id: &str| names.get(id).cloned().unwrap_or_else(|| "agent".into());

    // Ordre d'exécution : tri topologique sur les arêtes hors revue.
    let flow: Vec<&PipelineEdge> = p.edges.iter().filter(|e| !e.kind.is_loop_like()).collect();
    let mut order: Vec<&str> = Vec::new();
    let mut remaining: Vec<&str> = p.agents.iter().map(|a| a.agent.id.as_str()).collect();
    while !remaining.is_empty() {
        let ready: Vec<&str> = remaining
            .iter()
            .copied()
            .filter(|id| flow.iter().all(|e| e.to_agent_id != *id || order.contains(&e.from_agent_id.as_str())))
            .collect();
        // Cycle improbable (le moteur le refuse) : on évite la boucle infinie.
        let batch = if ready.is_empty() { remaining.clone() } else { ready };
        for id in &batch {
            order.push(id);
        }
        remaining.retain(|id| !batch.contains(id));
    }

    let mut out = String::new();
    out.push_str("Étapes à enchaîner dans cet ordre :\n\n");
    for (i, id) in order.iter().enumerate() {
        let (name, role) = label(id).unwrap_or_default();
        let preds: Vec<String> = flow.iter().filter(|e| e.to_agent_id == *id).map(|e| slug_of(&e.from_agent_id)).collect();
        let input = if preds.is_empty() {
            "reçoit la demande de l'utilisateur".to_owned()
        } else {
            format!("reçoit le résultat de {}", preds.iter().map(|s| format!("`{s}`")).collect::<Vec<_>>().join(", "))
        };
        out.push_str(&format!("{}. {} — {} ({name}, {role}) : {input}.\n", i + 1, invoke_phrase(target, &slug_of(id)), slug_of(id)));
    }
    let parallel: Vec<&&PipelineEdge> = flow.iter().filter(|e| e.kind == EdgeKind::Parallel).collect();
    if !parallel.is_empty() {
        out.push_str("\nLes agents reliés en parallèle peuvent travailler en même temps sur le même résultat amont.\n");
    }
    for e in flow.iter().filter(|e| e.condition.as_deref().is_some_and(|c| !c.trim().is_empty())) {
        let cond = e.condition.as_deref().unwrap_or_default();
        let (verb, text) = match cond.split_once(':') {
            Some(("not_contains", v)) => ("ne contient pas", v),
            Some(("contains", v)) => ("contient", v),
            _ => ("contient", cond),
        };
        out.push_str(&format!(
            "\nCondition : n'exécute `{}` que si la sortie de `{}` {verb} « {} » ; sinon ignore cette branche.\n",
            slug_of(&e.to_agent_id),
            slug_of(&e.from_agent_id),
            text.trim()
        ));
    }
    for e in p.edges.iter().filter(|e| e.kind == EdgeKind::Loop) {
        out.push_str(&format!(
            "\nBoucle : `{partner}` traite le travail de `{author}` ; si sa réponse ne remplit pas la condition d'arrêt ({stop}), renvoie-la à `{author}` pour qu'il reprenne son travail, puis recommence ; au plus {n} tour(s), puis garde le dernier résultat.\n",
            partner = slug_of(&e.to_agent_id),
            author = slug_of(&e.from_agent_id),
            stop = e.condition.as_deref().filter(|c| !c.trim().is_empty()).unwrap_or("APPROVED en première ligne"),
            n = e.max_iterations
        ));
    }
    for e in p.edges.iter().filter(|e| e.kind == EdgeKind::Dialogue) {
        out.push_str(&format!(
            "\nDialogue : `{a}` et `{b}` échangent à tour de rôle (au plus {n} tour(s){stop}) ; le résultat est la conversation.\n",
            a = slug_of(&e.from_agent_id),
            b = slug_of(&e.to_agent_id),
            n = e.max_iterations,
            stop = e.condition.as_deref().filter(|c| !c.trim().is_empty()).map(|c| format!(", arrêt dès que la réponse remplit : {c}")).unwrap_or_default()
        ));
    }
    for e in p.edges.iter().filter(|e| e.kind == EdgeKind::Review) {
        out.push_str(&format!(
            "\nBoucle de revue : `{reviewer}` relit le travail de `{author}`. Il répond `APPROVED` ou `REJECTED: <retours>`. \
             En cas de rejet, renvoie les retours à `{author}` pour correction puis relance la revue ; \
             au plus {n} itération(s), ensuite arrête-toi et signale le blocage.\n",
            reviewer = slug_of(&e.to_agent_id),
            author = slug_of(&e.from_agent_id),
            n = e.max_iterations
        ));
    }
    out.push_str("\nTermine par un récapitulatif : ce que chaque agent a produit et les points restant ouverts.\n");
    out
}

fn skill_file(target: ExportTarget, dir: &str, skill_slug: &str, s: &Skill) -> ExportFile {
    let manifest = SkillManifest::parse(&s.content).ok();
    let (name, description, body, tools) = match &manifest {
        Some(m) => (m.name.clone(), m.description.clone(), m.body.clone(), m.allowed_tools.clone()),
        None => (s.name.clone(), s.description.clone(), s.content.clone(), Vec::new()),
    };
    let mut fm = format!("---\nname: {}\ndescription: {}\n", q(skill_slug), q(if description.is_empty() { &name } else { &description }));
    if target == ExportTarget::Claude {
        let mut names: Vec<&str> = Vec::new();
        for t in &tools {
            if let Some(c) = capability(t) {
                for n in target.tool_names(c) {
                    if !names.contains(n) {
                        names.push(n);
                    }
                }
            }
        }
        if !names.is_empty() {
            fm.push_str(&format!("allowed-tools: {}\n", names.join(" ")));
        }
    }
    fm.push_str("---\n\n");
    ExportFile { path: format!("{dir}/{skill_slug}/SKILL.md"), content: format!("{fm}{body}\n") }
}

fn agent_file(
    target: ExportTarget,
    dir: &str,
    agent_slug: &str,
    a: &ExportAgent,
    skill_slugs: &[String],
    pipelines: &[String],
) -> ExportFile {
    let ag = &a.agent;
    let description = format!("{} ({}). {} Pipelines : {}.", ag.role, ag.name, first_line(&ag.system_prompt), pipelines.join(", "));
    let caps = declared_capabilities(&a.skills);
    let model = target.model(ag);
    let mut fm = String::from("---\n");
    match target {
        ExportTarget::Claude => {
            fm.push_str(&format!("name: {}\ndescription: {}\n", q(agent_slug), q(&description)));
            if let Some(caps) = &caps {
                let tools: Vec<&str> = caps.iter().flat_map(|c| target.tool_names(*c).iter().copied()).collect();
                if !tools.is_empty() {
                    fm.push_str(&format!("tools: {}\n", tools.join(", ")));
                }
            }
            if let Some(m) = model {
                fm.push_str(&format!("model: {}\n", q(&m)));
            }
            if !skill_slugs.is_empty() {
                fm.push_str("skills:\n");
                for s in skill_slugs {
                    fm.push_str(&format!("  - {}\n", q(s)));
                }
            }
        }
        ExportTarget::Copilot => {
            fm.push_str(&format!("name: {}\ndescription: {}\n", q(agent_slug), q(&description)));
            if let Some(caps) = &caps {
                let tools: Vec<String> =
                    caps.iter().flat_map(|c| target.tool_names(*c).iter().map(|t| q(t))).collect();
                if !tools.is_empty() {
                    fm.push_str(&format!("tools: [{}]\n", tools.join(", ")));
                }
            }
        }
        ExportTarget::Opencode => {
            fm.push_str(&format!("description: {}\nmode: subagent\n", q(&description)));
            if let Some(m) = model {
                fm.push_str(&format!("model: {}\n", q(&m)));
            }
            if let Some(caps) = &caps {
                let mut perms = String::new();
                for (cap, action) in [(Capability::Edit, "edit"), (Capability::Execute, "shell")] {
                    if !caps.contains(&cap) {
                        perms.push_str(&format!("  - action: {action}\n    resource: \"*\"\n    effect: deny\n"));
                    }
                }
                if !perms.is_empty() {
                    fm.push_str("permissions:\n");
                    fm.push_str(&perms);
                }
            }
        }
    }
    fm.push_str("---\n\n");
    let mut body = format!("# {} — {}\n\n{}\n", ag.name, ag.role, ag.system_prompt.trim());
    if !a.skills.is_empty() && target != ExportTarget::Claude {
        body.push_str("\n## Compétences\nCet agent s'appuie sur les skills suivants (voir le dossier des skills) :\n");
        for s in skill_slugs {
            body.push_str(&format!("- {s}\n"));
        }
    }
    let ext = if target == ExportTarget::Copilot { ".agent.md" } else { ".md" };
    ExportFile { path: format!("{dir}/{agent_slug}{ext}"), content: format!("{fm}{body}") }
}

fn pipeline_file(target: ExportTarget, p: &ExportPipeline, slug_name: &str, names: &HashMap<String, String>) -> ExportFile {
    let description = if p.pipeline.description.trim().is_empty() {
        format!("Pipeline AgentForge « {} »", p.pipeline.name)
    } else {
        p.pipeline.description.trim().to_owned()
    };
    let wf = workflow(target, p, names);
    let (path, fm, task) = match target {
        ExportTarget::Claude => (
            format!(".claude/commands/{slug_name}.md"),
            format!("---\ndescription: {}\nargument-hint: \"[tâche ou ticket]\"\n---\n\n", q(&description)),
            "$ARGUMENTS",
        ),
        ExportTarget::Copilot => (
            format!(".github/prompts/{slug_name}.prompt.md"),
            format!("---\ndescription: {}\nagent: \"agent\"\n---\n\n", q(&description)),
            "${input:task:Décris la tâche ou le ticket}",
        ),
        ExportTarget::Opencode => (
            format!(".opencode/commands/{slug_name}.md"),
            format!("---\ndescription: {}\n---\n\n", q(&description)),
            "$ARGUMENTS",
        ),
    };
    let content = format!(
        "{fm}Tu orchestres le pipeline « {} ».\n\nTâche : {task}\n\n{wf}",
        p.pipeline.name
    );
    ExportFile { path, content }
}

/// Construit tous les fichiers à écrire pour la cible choisie.
pub fn build_export(target: ExportTarget, pipelines: &[ExportPipeline]) -> Vec<ExportFile> {
    let (agents_dir, skills_dir) = match target {
        ExportTarget::Claude => (".claude/agents", ".claude/skills"),
        ExportTarget::Copilot => (".github/agents", ".github/skills"),
        ExportTarget::Opencode => (".opencode/agents", ".opencode/skills"),
    };
    let mut agent_names = Names::new();
    let mut skill_names = Names::new();
    let mut pipeline_names = Names::new();
    let mut files: Vec<ExportFile> = Vec::new();
    let mut done_agents: HashSet<String> = HashSet::new();
    let mut done_skills: HashSet<String> = HashSet::new();

    for p in pipelines {
        for a in &p.agents {
            agent_names.get(&a.agent.id, &a.agent.name);
        }
    }
    for p in pipelines {
        for a in &p.agents {
            if !done_agents.insert(a.agent.id.clone()) {
                continue;
            }
            let mut skill_slugs = Vec::new();
            for s in &a.skills {
                let sslug = skill_names.get(&s.id, &s.name);
                skill_slugs.push(sslug.clone());
                if done_skills.insert(s.id.clone()) {
                    files.push(skill_file(target, skills_dir, &sslug, s));
                }
            }
            let in_pipelines: Vec<String> = pipelines
                .iter()
                .filter(|q| q.agents.iter().any(|x| x.agent.id == a.agent.id))
                .map(|q| q.pipeline.name.clone())
                .collect();
            let aslug = agent_names.get(&a.agent.id, &a.agent.name);
            files.push(agent_file(target, agents_dir, &aslug, a, &skill_slugs, &in_pipelines));
        }
        let pslug = pipeline_names.get(&p.pipeline.id, &p.pipeline.name);
        files.push(pipeline_file(target, p, &pslug, &agent_names.by_id));
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use forge_core::models::{SkillOrigin, SkillStatus};

    use super::*;

    fn agent(id: &str, name: &str, role: &str) -> Agent {
        Agent { version: 1,
            id: id.into(),
            name: name.into(),
            role: role.into(),
            system_prompt: format!("Tu es {name}."),
            provider: LlmProvider::Anthropic,
            model: "claude-sonnet-5-5".into(),
            temperature: 0.2,
            max_iterations: 8,
            pos_x: 0.0,
            pos_y: 0.0,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn bundle() -> ExportPipeline {
        let skill = Skill {
            id: "s1".into(),
            name: "lecture".into(),
            description: "Lit le code".into(),
            content: "---\nname: lecture\ndescription: Lit le code\nallowed-tools:\n  - fs_read\n---\n\n# Étapes\n1. Lire".into(),
            origin: SkillOrigin::Static,
            status: SkillStatus::Approved,
            agent_id: None,
            created_at: Utc::now(),
        };
        let edge = |from: &str, to: &str, kind| PipelineEdge {
            id: format!("{from}{to}"),
            pipeline_id: "p".into(),
            from_agent_id: from.into(),
            to_agent_id: to.into(),
            kind,
            max_iterations: 3, condition: None,
        };
        ExportPipeline {
            pipeline: Pipeline { version: 1,
                id: "p".into(),
                name: "Jira → MR".into(),
                description: "Du ticket à la MR".into(),
                enabled: true,
                trigger: serde_json::json!({}),
                created_at: Utc::now(),
            },
            agents: vec![
                ExportAgent { agent: agent("a", "Dev Rust", "Développeur"), skills: vec![skill] },
                ExportAgent { agent: agent("b", "Reviewer", "Relecteur"), skills: vec![] },
            ],
            edges: vec![edge("a", "b", EdgeKind::Review)],
        }
    }

    #[test]
    fn claude_export_has_agents_skills_and_command() {
        let files = build_export(ExportTarget::Claude, &[bundle()]);
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.contains(&".claude/agents/dev-rust.md"));
        assert!(paths.contains(&".claude/skills/lecture/SKILL.md"));
        assert!(paths.contains(&".claude/commands/jira-mr.md"));
        let dev = files.iter().find(|f| f.path.ends_with("dev-rust.md")).map(|f| f.content.clone()).unwrap_or_default();
        assert!(dev.contains("tools: Read, Glob, Grep"));
        assert!(dev.contains("model: \"claude-sonnet-5-5\""));
        let cmd = files.iter().find(|f| f.path.contains("commands")).map(|f| f.content.clone()).unwrap_or_default();
        assert!(cmd.contains("Boucle de revue") && cmd.contains("$ARGUMENTS"));
    }

    #[test]
    fn opencode_and_copilot_use_their_layouts() {
        let oc = build_export(ExportTarget::Opencode, &[bundle()]);
        let dev = oc.iter().find(|f| f.path == ".opencode/agents/dev-rust.md").map(|f| f.content.clone()).unwrap_or_default();
        assert!(dev.contains("mode: subagent") && dev.contains("anthropic/claude-sonnet-5-5") && dev.contains("effect: deny"));
        let gh = build_export(ExportTarget::Copilot, &[bundle()]);
        assert!(gh.iter().any(|f| f.path == ".github/agents/dev-rust.agent.md"));
        assert!(gh.iter().any(|f| f.path == ".github/prompts/jira-mr.prompt.md"));
        assert!(gh.iter().any(|f| f.path == ".github/skills/lecture/SKILL.md"));
    }

    #[test]
    fn slug_strips_accents() {
        assert_eq!(slug("Reviewer Sécurité"), "reviewer-securite");
        assert_eq!(slug("!!!"), "item");
    }
}
