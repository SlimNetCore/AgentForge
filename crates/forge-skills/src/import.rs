//! Import d'un projet contenant déjà une organisation agentique : `.claude/`, `.github/` (Copilot)
//! ou `.opencode/`. Les sous-agents deviennent des agents, les `SKILL.md` des skills et les commandes /
//! prompts qui orchestrent plusieurs agents des pipelines (ordre de mention => enchaînement).
//!
//! Ce module ne fait que lire et interpréter les fichiers ; l'écriture en base est faite par l'appelant.

use std::path::{Path, PathBuf};

use forge_core::models::{EdgeKind, LlmProvider};
use serde_yaml_ng::Value;

use crate::error::SkillResult;
use crate::export::slug;
use crate::manifest::SkillManifest;

const DEFAULT_MODEL: &str = "claude-sonnet-5-5";

#[derive(Debug, Clone, PartialEq)]
pub struct ImportedAgent {
    pub slug: String,
    pub name: String,
    pub role: String,
    pub system_prompt: String,
    pub provider: LlmProvider,
    pub model: String,
    pub max_iterations: i64,
    /// Slugs des skills à rattacher.
    pub skills: Vec<String>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportedSkill {
    pub slug: String,
    pub name: String,
    pub description: String,
    /// Manifeste SKILL.md normalisé (frontmatter AgentForge).
    pub content: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportedPipeline {
    pub name: String,
    pub description: String,
    /// Slugs des agents, dans l'ordre d'exécution.
    pub agents: Vec<String>,
    /// (de, vers, type, itérations max)
    pub edges: Vec<(String, String, EdgeKind, i64)>,
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportBundle {
    /// Formats détectés : « Claude Code », « GitHub Copilot », « OpenCode ».
    pub formats: Vec<String>,
    pub agents: Vec<ImportedAgent>,
    pub skills: Vec<ImportedSkill>,
    pub pipelines: Vec<ImportedPipeline>,
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------- utilitaires

/// Sépare le frontmatter YAML du corps ; frontmatter invalide => corps complet + avertissement.
fn split_frontmatter(content: &str, file: &str, warnings: &mut Vec<String>) -> (serde_yaml_ng::Mapping, String) {
    let text = content.trim_start_matches('\u{feff}');
    let Some(rest) = text.trim_start().strip_prefix("---") else {
        return (Default::default(), text.trim().to_owned());
    };
    let Some((yaml, body)) = rest.split_once("\n---") else {
        return (Default::default(), text.trim().to_owned());
    };
    match serde_yaml_ng::from_str::<Value>(yaml) {
        Ok(Value::Mapping(m)) => (m, body.trim().to_owned()),
        Ok(_) => (Default::default(), body.trim().to_owned()),
        Err(e) => {
            warnings.push(format!("{file} : frontmatter illisible ({e})"));
            (Default::default(), body.trim().to_owned())
        }
    }
}

fn get_str(m: &serde_yaml_ng::Mapping, key: &str) -> Option<String> {
    m.get(key).and_then(Value::as_str).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Liste fournie en YAML (`[a, b]`, `- a`) ou en chaîne (`a, b` / `a b`).
fn get_list(m: &serde_yaml_ng::Mapping, key: &str) -> Vec<String> {
    match m.get(key) {
        Some(Value::Sequence(s)) => s.iter().filter_map(Value::as_str).map(|x| x.trim().to_owned()).filter(|x| !x.is_empty()).collect(),
        Some(Value::String(s)) => {
            s.split(|c: char| c == ',' || c.is_whitespace()).map(str::trim).filter(|x| !x.is_empty()).map(str::to_owned).collect()
        }
        _ => Vec::new(),
    }
}

/// `dev-rust` -> `Dev Rust`
fn humanize(s: &str) -> String {
    if s.contains(' ') || !(s.contains('-') || s.contains('_')) {
        return s.to_owned();
    }
    s.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn first_sentence(s: &str) -> String {
    let line = s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let cut = line.find(". ").map_or(line.len(), |i| i + 1);
    line[..cut].chars().take(90).collect()
}

fn read_dir_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.filter_map(Result::ok).map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn md_files(dir: &Path) -> Vec<PathBuf> {
    read_dir_files(dir).into_iter().filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))).collect()
}

/// Nom de fichier sans extension(s) `.md`, `.agent.md`, `.prompt.md`.
fn stem(p: &Path) -> String {
    let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    n.trim_end_matches(".md").trim_end_matches(".agent").trim_end_matches(".prompt").to_owned()
}

/// Outils des autres plateformes -> outils AgentForge.
fn map_tools(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |t: &[&str]| {
        for x in t {
            if !out.iter().any(|o| o == x) {
                out.push((*x).to_owned());
            }
        }
    };
    for n in names {
        // `Bash(git push *)` -> `bash`
        let key = n.split('(').next().unwrap_or(n).trim().to_ascii_lowercase();
        match key.as_str() {
            "read" | "glob" | "grep" | "view" | "search" | "fs_read" | "fs_list" => add(&["fs_read", "fs_list"]),
            "write" | "edit" | "multiedit" | "fs_write" => add(&["fs_write"]),
            "bash" | "shell" | "execute" => add(&["git_create_branch", "git_commit", "git_push", "run_tests"]),
            other if crate::export::is_agentforge_tool(other) => add(&[other]),
            _ => {}
        }
    }
    out
}

fn map_model(raw: Option<String>, tool: &str, file: &str, warnings: &mut Vec<String>) -> (LlmProvider, String) {
    let default = (LlmProvider::Anthropic, DEFAULT_MODEL.to_owned());
    let Some(raw) = raw else { return default };
    let m = raw.trim().to_owned();
    // OpenCode : `provider/model#variante`
    if let Some((prov, model)) = m.split_once('/') {
        let model = model.split('#').next().unwrap_or(model).to_owned();
        return match prov.to_ascii_lowercase().as_str() {
            "anthropic" => (LlmProvider::Anthropic, model),
            "openai" => (LlmProvider::OpenAi, model),
            "ollama" => (LlmProvider::Ollama, model),
            "google" | "gemini" => (LlmProvider::Gemini, model),
            other => {
                warnings.push(format!("{file} : fournisseur « {other} » non géré, modèle par défaut utilisé"));
                default
            }
        };
    }
    match m.to_ascii_lowercase().as_str() {
        "inherit" | "" => default,
        "sonnet" => (LlmProvider::Anthropic, "claude-sonnet-5-5".into()),
        "opus" => (LlmProvider::Anthropic, "claude-opus-5-5".into()),
        "haiku" => (LlmProvider::Anthropic, "claude-haiku-5-5".into()),
        "fable" => (LlmProvider::Anthropic, "claude-fable-5-2".into()),
        l if l.starts_with("claude") => (LlmProvider::Anthropic, m),
        l if l.starts_with("gemini") => (LlmProvider::Gemini, m),
        l if l.starts_with("gpt") || l.starts_with("o1") || l.starts_with("o3") || l.starts_with("o4") => (LlmProvider::OpenAi, m),
        _ => {
            if tool != "Copilot" {
                warnings.push(format!("{file} : modèle « {m} » inconnu, modèle par défaut utilisé"));
            }
            default
        }
    }
}

// ---------------------------------------------------------------- lecture

struct Layout {
    format: &'static str,
    tool: &'static str,
    base: PathBuf,
    agents: &'static [&'static str],
    skills: &'static [&'static str],
    commands: &'static [&'static str],
}

fn layouts(root: &Path) -> Vec<Layout> {
    // On accepte soit la racine du projet, soit directement le dossier `.claude` / `.github` / `.opencode`.
    let name = root.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let base = |dot: &str| if name == dot { root.to_path_buf() } else { root.join(dot) };
    vec![
        Layout { format: "Claude Code", tool: "Claude", base: base(".claude"), agents: &["agents"], skills: &["skills"], commands: &["commands"] },
        Layout { format: "GitHub Copilot", tool: "Copilot", base: base(".github"), agents: &["agents"], skills: &["skills"], commands: &["prompts"] },
        Layout {
            format: "OpenCode",
            tool: "OpenCode",
            base: base(".opencode"),
            agents: &["agents", "agent", "mode", "modes"],
            skills: &["skills", "skill"],
            commands: &["commands", "command"],
        },
    ]
}

fn read_agents(l: &Layout, bundle: &mut ImportBundle) {
    for sub in l.agents {
        for path in md_files(&l.base.join(sub)) {
            let file = path.display().to_string();
            let Ok(content) = std::fs::read_to_string(&path) else {
                bundle.warnings.push(format!("{file} : fichier illisible"));
                continue;
            };
            let (fm, body) = split_frontmatter(&content, &file, &mut bundle.warnings);
            let raw_name = get_str(&fm, "name").unwrap_or_else(|| stem(&path));
            let agent_slug = slug(&raw_name);
            if bundle.agents.iter().any(|a| a.slug == agent_slug) {
                continue;
            }
            let (provider, model) = map_model(get_str(&fm, "model"), l.tool, &file, &mut bundle.warnings);
            let max_iterations = fm.get("maxTurns").and_then(Value::as_i64).filter(|n| *n > 0).unwrap_or(10);
            let description = get_str(&fm, "description").unwrap_or_default();
            bundle.agents.push(ImportedAgent {
                slug: agent_slug,
                name: humanize(&raw_name),
                role: if description.is_empty() { "Agent importé".into() } else { first_sentence(&description) },
                system_prompt: if body.is_empty() { description } else { body },
                provider,
                model,
                max_iterations,
                skills: get_list(&fm, "skills").iter().map(|s| slug(s)).collect(),
                source: format!("{}/{}", l.format, path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            });
        }
    }
}

fn read_skills(l: &Layout, bundle: &mut ImportBundle) {
    for sub in l.skills {
        for dir in read_dir_files(&l.base.join(sub)) {
            let file = dir.join("SKILL.md");
            let Ok(content) = std::fs::read_to_string(&file) else { continue };
            let label = file.display().to_string();
            let (fm, body) = split_frontmatter(&content, &label, &mut bundle.warnings);
            let dir_name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let name = get_str(&fm, "name").unwrap_or(dir_name);
            let skill_slug = slug(&name);
            if bundle.skills.iter().any(|s| s.slug == skill_slug) {
                continue;
            }
            let description = get_str(&fm, "description").unwrap_or_else(|| name.clone());
            let manifest = SkillManifest { name: skill_slug.clone(), description: description.clone(), allowed_tools: map_tools(&get_list(&fm, "allowed-tools")), body };
            match manifest.render() {
                Ok(content) => bundle.skills.push(ImportedSkill {
                    slug: skill_slug.clone(),
                    name: skill_slug,
                    description,
                    content,
                    source: format!("{}/{}", l.format, label),
                }),
                Err(e) => bundle.warnings.push(format!("{label} : {e}")),
            }
        }
    }
}

/// Position du mot `needle` (insensible à la casse) dans `hay`, hors suite de lettres/chiffres/`-`/`_`.
fn find_word(hay: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let (h, n) = (hay.to_lowercase(), needle.to_lowercase());
    let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut from = 0;
    while let Some(i) = h[from..].find(&n) {
        let start = from + i;
        let end = start + n.len();
        let before_ok = h[..start].chars().next_back().is_none_or(|c| !word(c));
        let after_ok = h[end..].chars().next().is_none_or(|c| !word(c));
        if before_ok && after_ok {
            return Some(start);
        }
        from = start + n.len().max(1);
        if from >= h.len() {
            break;
        }
    }
    None
}

type Edge = (String, String, EdgeKind, i64);

/// Enchaînement décrit par un texte (commande, prompt, fichier d'instructions) : agents dans l'ordre de
/// première mention, boucles de revue reconnues, puis délégation de chaque agent au suivant.
fn flow_from_text(body: &str, agents: &[ImportedAgent]) -> Option<(Vec<String>, Vec<Edge>)> {
    let mut found: Vec<(usize, &ImportedAgent)> =
        agents.iter().filter_map(|a| find_word(body, &a.slug).or_else(|| find_word(body, &a.name)).map(|i| (i, a))).collect();
    found.sort_by_key(|(i, _)| *i);
    let order: Vec<String> = found.iter().map(|(_, a)| a.slug.clone()).collect();
    if order.is_empty() {
        return None;
    }

    // Boucles de revue : « `reviewer` relit le travail de `author` … au plus N itération(s) ».
    let mut edges: Vec<Edge> = Vec::new();
    for line in body.lines() {
        let low = line.to_lowercase();
        let reviewish = low.contains("relit") || low.contains("revue") || low.contains("review");
        if !reviewish {
            continue;
        }
        let mut mentions: Vec<(usize, &str)> = order.iter().filter_map(|s| find_word(line, s).map(|i| (i, s.as_str()))).collect();
        mentions.sort_by_key(|(i, _)| *i);
        if mentions.len() < 2 {
            continue;
        }
        let (reviewer, author) = if low.contains("relit le travail de") {
            (mentions[0].1, mentions[1].1)
        } else {
            let (a, b) = (mentions[0].1, mentions[1].1);
            // Sans formule explicite, seul le nom permet de dire qui relit qui. Deux relecteurs cités sur la
            // même ligne (« review-domain puis review-tests ») se suivent, ils ne se relisent pas l'un
            // l'autre ; et deux agents dont aucun n'est relecteur ne forment pas une revue. Une boucle de
            // revue inventée ferait échouer le pipeline : dans le doute, on garde une simple délégation.
            let looks = |s: &str| ["review", "relect", "relir", "correct", "audit", "valid", "critique", "qa"].iter().any(|k| s.to_lowercase().contains(k));
            if looks(a) == looks(b) {
                continue;
            }
            if looks(a) { (a, b) } else { (b, a) }
        };
        let n = low.find("au plus ").and_then(|i| low[i + 8..].split(|c: char| !c.is_ascii_digit()).next()?.parse::<i64>().ok()).unwrap_or(3);
        if !edges.iter().any(|e| e.2 == EdgeKind::Review && e.0 == author && e.1 == reviewer) {
            edges.push((author.to_owned(), reviewer.to_owned(), EdgeKind::Review, n.max(1)));
        }
    }
    // Enchaînement : chaque agent mentionné délègue au suivant (sauf si une revue relie déjà la paire).
    for w in order.windows(2) {
        let linked = edges.iter().any(|e| (e.0 == w[0] && e.1 == w[1]) || (e.0 == w[1] && e.1 == w[0]));
        if !linked {
            edges.push((w[0].clone(), w[1].clone(), EdgeKind::Delegation, 3));
        }
    }
    Some((order, edges))
}

fn read_pipelines(l: &Layout, bundle: &mut ImportBundle) {
    for sub in l.commands {
        for path in md_files(&l.base.join(sub)) {
            let file = path.display().to_string();
            let Ok(content) = std::fs::read_to_string(&path) else { continue };
            let (fm, body) = split_frontmatter(&content, &file, &mut bundle.warnings);
            // Une commande sans rapport avec des agents n'est pas un pipeline.
            let Some((order, edges)) = flow_from_text(&body, &bundle.agents) else { continue };
            let name = humanize(&stem(&path));
            if bundle.pipelines.iter().any(|p| p.name == name) {
                continue;
            }
            bundle.pipelines.push(ImportedPipeline {
                name,
                description: get_str(&fm, "description").unwrap_or_default(),
                agents: order,
                edges,
                source: format!("{}/{}", l.format, path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            });
        }
    }
}

/// Vrai si ajouter la dépendance `from -> to` créerait un cycle (les boucles de revue ne comptent pas).
fn would_cycle(edges: &[Edge], from: &str, to: &str) -> bool {
    let mut stack = vec![to.to_owned()];
    let mut seen: Vec<String> = Vec::new();
    while let Some(n) = stack.pop() {
        if n == from {
            return true;
        }
        if seen.contains(&n) {
            continue;
        }
        for e in edges.iter().filter(|e| e.2 != EdgeKind::Review && e.0 == n) {
            stack.push(e.1.clone());
        }
        seen.push(n);
    }
    false
}

/// Ajoute un lien à la carte s'il n'existe pas déjà entre ces deux agents et s'il ne crée pas de cycle.
fn add_edge(edges: &mut Vec<Edge>, edge: Edge, warnings: &mut Vec<String>) {
    if edge.0 == edge.1 || edges.iter().any(|e| (e.0 == edge.0 && e.1 == edge.1) || (e.0 == edge.1 && e.1 == edge.0)) {
        return;
    }
    if edge.2 != EdgeKind::Review && would_cycle(edges, &edge.0, &edge.1) {
        warnings.push(format!("Lien {} → {} ignoré : il créerait une boucle dans le pipeline.", edge.0, edge.1));
        return;
    }
    edges.push(edge);
}

/// Fichiers d'instructions du projet, qui décrivent souvent l'enchaînement des agents.
fn instruction_files(root: &Path, layouts: &[Layout]) -> Vec<PathBuf> {
    let project = if layouts.iter().any(|l| l.base == root) { root.parent().unwrap_or(root).to_path_buf() } else { root.to_path_buf() };
    let mut files = vec![project.join("CLAUDE.md"), project.join("AGENTS.md")];
    for l in layouts {
        files.push(l.base.join("CLAUDE.md"));
        files.push(l.base.join("AGENTS.md"));
        files.push(l.base.join("copilot-instructions.md"));
    }
    files.into_iter().filter(|f| f.is_file()).collect()
}

/// Analyse `root` (racine d'un projet ou dossier `.claude` / `.github` / `.opencode`).
///
/// Un seul pipeline est renvoyé, la carte complète : il contient TOUS les agents trouvés et réunit
/// leurs interactions, déduites dans l'ordre des commandes et prompts d'orchestration, des fichiers
/// d'instructions du projet, puis des mentions d'un agent dans les instructions d'un autre.
pub fn scan_dir(root: &Path) -> SkillResult<ImportBundle> {
    let mut bundle = ImportBundle::default();
    if !root.is_dir() {
        bundle.warnings.push(format!("{} n'est pas un dossier", root.display()));
        return Ok(bundle);
    }
    let all = layouts(root);
    for l in all.iter().filter(|l| l.base.is_dir()) {
        let (a, s) = (bundle.agents.len(), bundle.skills.len());
        read_agents(l, &mut bundle);
        read_skills(l, &mut bundle);
        if bundle.agents.len() > a || bundle.skills.len() > s || ["agents", "agent", "skills", "commands", "prompts"].iter().any(|d| l.base.join(d).is_dir()) {
            bundle.formats.push(l.format.to_owned());
        }
    }
    // Les commandes ne sont lues qu'une fois tous les agents connus (ils peuvent venir d'un autre dossier).
    for l in all.iter().filter(|l| l.base.is_dir()) {
        read_pipelines(l, &mut bundle);
    }
    if bundle.agents.is_empty() {
        return Ok(bundle);
    }

    // --- Carte complète : union des interactions, de la source la plus explicite à la plus implicite.
    let mut edges: Vec<Edge> = Vec::new();
    let mut ordered: Vec<String> = Vec::new();
    let remember = |ordered: &mut Vec<String>, slugs: &[String]| {
        for s in slugs {
            if !ordered.contains(s) {
                ordered.push(s.clone());
            }
        }
    };
    for p in bundle.pipelines.clone() {
        remember(&mut ordered, &p.agents);
        for e in p.edges {
            add_edge(&mut edges, e, &mut bundle.warnings);
        }
    }
    for file in instruction_files(root, &all) {
        let Ok(content) = std::fs::read_to_string(&file) else { continue };
        if let Some((order, found)) = flow_from_text(&content, &bundle.agents) {
            // Un seul agent cité ne dit rien de l'enchaînement.
            if order.len() >= 2 {
                remember(&mut ordered, &order);
                for e in found {
                    add_edge(&mut edges, e, &mut bundle.warnings);
                }
            }
        }
    }
    // Un agent qui en cite un autre dans ses instructions lui passe la main.
    for a in bundle.agents.clone() {
        let mut cited: Vec<(usize, String)> = bundle
            .agents
            .iter()
            .filter(|b| b.slug != a.slug)
            .filter_map(|b| find_word(&a.system_prompt, &b.slug).or_else(|| find_word(&a.system_prompt, &b.name)).map(|i| (i, b.slug.clone())))
            .collect();
        cited.sort_by_key(|(i, _)| *i);
        for (_, target) in cited {
            remember(&mut ordered, &[a.slug.clone(), target.clone()]);
            add_edge(&mut edges, (a.slug.clone(), target, EdgeKind::Delegation, 3), &mut bundle.warnings);
        }
    }
    let all_slugs: Vec<String> = bundle.agents.iter().map(|a| a.slug.clone()).collect();
    remember(&mut ordered, &all_slugs);

    let folder = root.file_name().map(|n| n.to_string_lossy().trim_start_matches('.').to_owned()).unwrap_or_default();
    let project = if all.iter().any(|l| l.base == root) {
        root.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or(folder)
    } else {
        folder
    };
    // Une seule commande d'orchestration : la carte complète porte son nom et sa description.
    let (name, description) = match bundle.pipelines.as_slice() {
        [only] => (only.name.clone(), only.description.clone()),
        _ => (humanize(&project), format!("Pipeline importé du dossier « {project} »")),
    };
    if edges.is_empty() && bundle.agents.len() > 1 {
        bundle.warnings.push(
            "Aucune interaction entre agents n'a pu être déduite (ni commande d'orchestration, ni fichier d'instructions, ni agent qui en cite un autre) : \
             les agents sont réunis dans le pipeline sans liens, à relier dans le Studio."
                .into(),
        );
    }
    let full = ImportedPipeline { name, description, agents: ordered, edges, source: "carte complète".into() };
    // Un import = un seul pipeline. Les commandes ont servi à déduire les liens ; elles ne deviennent pas
    // des pipelines à part, qui encombreraient la liste avec un schéma partiel par commande.
    bundle.pipelines = vec![full];
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{build_export, ExportAgent, ExportPipeline, ExportTarget};
    use chrono::Utc;
    use forge_core::models::{Agent, Pipeline, PipelineEdge, Skill, SkillOrigin, SkillStatus};

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, content);
    }

    #[test]
    fn imports_hand_written_claude_project() {
        let dir = tempfile::tempdir().map(|d| d.keep()).unwrap_or_default();
        write(&dir, ".claude/agents/ecrivain.md", "---\nname: ecrivain\ndescription: Écrit des histoires. Très créatif.\nmodel: opus\nskills: narration\n---\n\nTu écris des livres.");
        write(&dir, ".claude/agents/correcteur.md", "---\nname: correcteur\ndescription: Corrige\ntools: Read, Grep\n---\n\nTu corriges.");
        write(&dir, ".claude/skills/narration/SKILL.md", "---\nname: narration\ndescription: Raconter\nallowed-tools: Read Grep\n---\n\n# Etapes\n1. Plan");
        write(&dir, ".claude/commands/livre.md", "---\ndescription: Livre complet\n---\n\nDemande à @ecrivain de rédiger puis à `correcteur` de relire.");
        let b = scan_dir(&dir).unwrap_or_default();
        assert_eq!(b.formats, vec!["Claude Code"]);
        assert_eq!(b.agents.len(), 2);
        let w = b.agents.iter().find(|a| a.slug == "ecrivain").map(|a| (a.model.clone(), a.skills.clone(), a.role.clone()));
        assert_eq!(w, Some(("claude-opus-5-5".into(), vec!["narration".into()], "Écrit des histoires.".into())));
        assert_eq!(b.skills.len(), 1);
        assert!(b.skills[0].content.contains("fs_read"));
        assert_eq!(b.pipelines.len(), 1);
        assert_eq!(b.pipelines[0].agents, vec!["ecrivain", "correcteur"]);
        assert_eq!(b.pipelines[0].edges.len(), 1);
    }

    #[test]
    fn roundtrips_an_exported_pipeline() {
        let mk = |id: &str, name: &str| Agent { version: 1,
            id: id.into(),
            name: name.into(),
            role: "Rôle".into(),
            system_prompt: format!("Tu es {name}."),
            provider: LlmProvider::Anthropic,
            model: "claude-sonnet-5-5".into(),
            temperature: 0.2,
            max_iterations: 8,
            pos_x: 0.0,
            pos_y: 0.0,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let skill = Skill {
            id: "s".into(),
            name: "lecture".into(),
            description: "Lit".into(),
            content: "---\nname: lecture\ndescription: Lit\nallowed-tools:\n  - fs_read\n---\n\ncorps".into(),
            origin: SkillOrigin::Static,
            status: SkillStatus::Approved,
            agent_id: None,
            created_at: Utc::now(),
        };
        let p = ExportPipeline {
            pipeline: Pipeline { version: 1, id: "p".into(), name: "Jira MR".into(), description: "d".into(), enabled: true, trigger: serde_json::json!({}), created_at: Utc::now() },
            agents: vec![ExportAgent { agent: mk("a", "Dev Rust"), skills: vec![skill] }, ExportAgent { agent: mk("b", "Reviewer"), skills: vec![] }],
            edges: vec![PipelineEdge { id: "e".into(), pipeline_id: "p".into(), from_agent_id: "a".into(), to_agent_id: "b".into(), kind: EdgeKind::Review, max_iterations: 4, condition: None }],
        };
        for target in [ExportTarget::Claude, ExportTarget::Copilot, ExportTarget::Opencode] {
            let dir = tempfile::tempdir().map(|d| d.keep()).unwrap_or_default();
            for f in build_export(target, std::slice::from_ref(&p)) {
                write(&dir, &f.path, &f.content);
            }
            let b = scan_dir(&dir).unwrap_or_default();
            assert_eq!(b.agents.len(), 2, "{target:?}");
            assert_eq!(b.skills.len(), 1, "{target:?}");
            assert_eq!(b.pipelines.len(), 1, "{target:?}");
            let edge = &b.pipelines[0].edges;
            assert_eq!(edge.len(), 1, "{target:?} {edge:?}");
            assert_eq!(edge[0], ("dev-rust".into(), "reviewer".into(), EdgeKind::Review, 4), "{target:?}");
        }
    }

    #[test]
    fn full_map_is_inferred_without_any_command() {
        let dir = tempfile::tempdir().map(|d| d.keep()).unwrap_or_default();
        // Un chef d'orchestre qui cite ses sous-agents, et un fichier d'instructions qui décrit une revue.
        write(&dir, ".claude/agents/chef.md", "---\nname: chef\ndescription: Coordonne\n---\n\nTu confies la rédaction à @redacteur puis l'illustration à `illustrateur`.");
        write(&dir, ".claude/agents/redacteur.md", "---\nname: redacteur\ndescription: Écrit\n---\n\nTu écris.");
        write(&dir, ".claude/agents/illustrateur.md", "---\nname: illustrateur\ndescription: Dessine\n---\n\nTu dessines.");
        write(&dir, ".claude/agents/relecteur.md", "---\nname: relecteur\ndescription: Relit\n---\n\nTu relis.");
        write(&dir, "CLAUDE.md", "# Projet\n\nLe relecteur fait la revue du travail du redacteur.\n");
        let b = scan_dir(&dir).unwrap_or_default();
        assert_eq!(b.pipelines.len(), 1, "une seule carte complète");
        let p = &b.pipelines[0];
        assert_eq!(p.agents.len(), 4, "tous les agents sont sur la carte : {:?}", p.agents);
        let has = |from: &str, to: &str, kind: EdgeKind| p.edges.iter().any(|e| e.0 == from && e.1 == to && e.2 == kind);
        assert!(has("chef", "redacteur", EdgeKind::Delegation), "{:?}", p.edges);
        assert!(has("chef", "illustrateur", EdgeKind::Delegation), "{:?}", p.edges);
        assert!(has("redacteur", "relecteur", EdgeKind::Review), "{:?}", p.edges);
    }

    #[test]
    fn cyclic_links_are_dropped_and_commands_do_not_become_pipelines() {
        let dir = tempfile::tempdir().map(|d| d.keep()).unwrap_or_default();
        write(&dir, ".claude/agents/a.md", "---\nname: alpha\ndescription: A\n---\n\nPasse la main à beta.");
        write(&dir, ".claude/agents/b.md", "---\nname: beta\ndescription: B\n---\n\nRenvoie à alpha si besoin.");
        write(&dir, ".claude/agents/c.md", "---\nname: gamma\ndescription: C\n---\n\nSeul.");
        write(&dir, ".claude/commands/un.md", "Lance alpha puis beta.");
        write(&dir, ".claude/commands/deux.md", "Lance gamma puis alpha.");
        let b = scan_dir(&dir).unwrap_or_default();
        assert_eq!(b.pipelines.len(), 1, "une seule carte complète, pas de pipeline par commande");
        let full = &b.pipelines[0];
        assert_eq!(full.agents.len(), 3);
        // alpha -> beta existe ; beta -> alpha fermerait la boucle : ignoré.
        assert!(full.edges.iter().any(|e| e.0 == "alpha" && e.1 == "beta"));
        assert!(!full.edges.iter().any(|e| e.0 == "beta" && e.1 == "alpha"));
        assert!(full.edges.iter().any(|e| e.0 == "gamma" && e.1 == "alpha"));
    }

    #[test]
    fn two_reviewers_on_one_line_are_chained_not_looped() {
        let dir = tempfile::tempdir().map(|d| d.keep()).unwrap_or_default();
        write(&dir, ".claude/agents/a.md", "---
name: review-domain
description: A
---

Relit le domaine.");
        write(&dir, ".claude/agents/b.md", "---
name: review-hexagonal
description: B
---

Relit l'architecture.");
        write(&dir, ".claude/commands/review.md", "Lance la review : review-domain puis review-hexagonal.");
        let b = scan_dir(&dir).unwrap_or_default();
        let edges = &b.pipelines[0].edges;
        assert!(edges.iter().all(|e| e.2 != EdgeKind::Review), "aucune boucle de revue entre deux relecteurs : {edges:?}");
        assert!(edges.iter().any(|e| e.0 == "review-domain" && e.1 == "review-hexagonal" && e.2 == EdgeKind::Delegation), "{edges:?}");
    }

    #[test]
    fn find_word_respects_boundaries() {
        assert_eq!(find_word("le dev-rust-2 puis dev-rust.", "dev-rust"), Some(19));
        assert_eq!(find_word("rien", "dev"), None);
    }
}
