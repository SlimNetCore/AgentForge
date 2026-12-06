//! Paquet AgentForge : un fichier JSON qui contient TOUT ce qu'il faut pour rejouer un pipeline dans la plateforme :
//! agents (modèle, instructions, outils, options, mémoire, connexions), skills, liens, réglages du pipeline (paramètres,
//! mode, objectif, évaluation), serveurs MCP, connexions, espace de travail, accès web et bac à sable.
//! Les secrets du trousseau (clés API, jetons) ne sortent jamais de la machine.

use std::collections::{HashMap, HashSet};

use forge_core::models::{Agent, AgentOptions, Pipeline, PipelineEdge, Skill, SkillStatus};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::State;

use crate::commands::pipelines::ImportReport;
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

pub const FORMAT: &str = "agentforge-pipeline";
pub const EXTENSION: &str = ".agentforge.json";

#[derive(Serialize, Deserialize)]
struct PkgAgent {
    agent: Agent,
    /// `None` = tous les outils.
    tools: Option<Vec<String>>,
    #[serde(default)]
    connections: Vec<String>,
    #[serde(default)]
    options: AgentOptions,
    #[serde(default)]
    memories: Vec<String>,
    /// Identifiants (du paquet) des skills attribués.
    #[serde(default)]
    skills: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct PkgPipeline {
    pipeline: Pipeline,
    agents: Vec<String>,
    edges: Vec<PipelineEdge>,
    /// `params`, `goal`, `mode`, `eval`.
    #[serde(default)]
    settings: Map<String, Value>,
    /// Mémoire partagée : (auteur, note).
    #[serde(default)]
    memory: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize)]
struct Package {
    format: String,
    version: u32,
    exported_at: String,
    pipelines: Vec<PkgPipeline>,
    agents: Vec<PkgAgent>,
    skills: Vec<Skill>,
    #[serde(default)]
    mcp_servers: Vec<Value>,
    #[serde(default)]
    connections: Vec<Value>,
    #[serde(default)]
    workspace: Option<Value>,
    #[serde(default)]
    sandbox: Option<Value>,
    #[serde(default)]
    web: Option<Value>,
}

const PIPELINE_SETTINGS: [(&str, &str); 5] =
    [("params", "pipeline_params"), ("goal", "pipeline_goal"), ("mode", "pipeline_mode"), ("eval", "eval"), ("guardrails", "guardrails")];

fn items(v: Option<Value>, field: &str) -> Vec<Value> {
    v.and_then(|v| v.get(field).and_then(Value::as_array).cloned()).unwrap_or_default()
}

fn name_of(v: &Value) -> &str {
    v.get("name").and_then(Value::as_str).unwrap_or_default()
}

async fn build_package(state: &AppState, pipeline_ids: &[String], include_env: bool) -> CommandResult<Package> {
    let mut agents: Vec<PkgAgent> = Vec::new();
    let mut skills: Vec<Skill> = Vec::new();
    let mut pipelines = Vec::new();
    let mut seen = HashSet::new();

    for pid in pipeline_ids {
        let pipeline = state.db.get_pipeline(pid).await?;
        let agent_ids = state.db.list_pipeline_agents(pid).await?;
        let mut settings = Map::new();
        for (name, key) in PIPELINE_SETTINGS {
            if let Some(v) = state.db.get_setting(&format!("{key}:{pid}")).await? {
                settings.insert(name.into(), v);
            }
        }
        for aid in &agent_ids {
            if !seen.insert(aid.clone()) {
                continue;
            }
            let agent = state.db.get_agent(aid).await?;
            let mut skill_ids = Vec::new();
            for s in state.db.skills_for_agent(aid).await? {
                if s.status != SkillStatus::Approved {
                    continue;
                }
                skill_ids.push(s.id.clone());
                if !skills.iter().any(|x| x.id == s.id) {
                    skills.push(s);
                }
            }
            agents.push(PkgAgent {
                tools: state.db.agent_tools(aid).await?,
                connections: state.db.agent_connection_ids(aid).await?,
                options: state.db.agent_options(aid).await?,
                memories: state.db.list_memories(aid).await?.into_iter().map(|m| m.content).collect(),
                skills: skill_ids,
                agent,
            });
        }
        let memory = state.db.list_pipeline_memories(pid).await?.into_iter().map(|m| (m.author, m.content)).collect();
        pipelines.push(PkgPipeline { pipeline, agents: agent_ids, edges: state.db.list_edges(pid).await?, settings, memory });
    }

    // Serveurs MCP : ceux que les agents nomment, ou tous si un agent n'en restreint aucun.
    let all_servers = items(state.db.get_setting("mcp_servers").await?, "servers");
    let wants_all = agents.iter().any(|a| !a.connections.iter().any(|c| c.starts_with("mcp:")));
    let wanted: HashSet<&str> = agents.iter().flat_map(|a| a.connections.iter()).filter_map(|c| c.strip_prefix("mcp:")).filter(|n| *n != "-").collect();
    let mcp_servers = all_servers
        .into_iter()
        .filter(|s| wants_all || wanted.contains(name_of(s)))
        .map(|mut s| {
            if !include_env && let Some(env) = s.get_mut("env").and_then(Value::as_object_mut) {
                env.values_mut().for_each(|v| *v = Value::String(String::new()));
            }
            s
        })
        .collect();

    // Connexions (dossiers, dépôts, tickets) nommées par les agents. Les jetons restent dans le trousseau.
    let used: HashSet<&str> = agents.iter().flat_map(|a| a.connections.iter()).map(String::as_str).filter(|c| !c.starts_with("mcp:")).collect();
    let all_connections = items(state.db.get_setting("connections").await?, "items");
    let connections = all_connections.into_iter().filter(|c| c.get("id").and_then(Value::as_str).is_some_and(|id| used.contains(id))).collect();

    Ok(Package {
        format: FORMAT.into(),
        version: 1,
        exported_at: chrono::Utc::now().to_rfc3339(),
        pipelines,
        agents,
        skills,
        mcp_servers,
        connections,
        workspace: state.db.get_setting("workspace").await?,
        sandbox: state.db.get_setting("sandbox").await?,
        web: state.db.get_setting("web").await?,
    })
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "pipeline".into() } else { out }
}

/// Contenu du paquet (aperçu), sans rien écrire.
#[tauri::command]
pub async fn package_preview(state: State<'_, AppState>, pipeline_ids: Vec<String>, include_env: bool) -> CommandResult<String> {
    let pkg = build_package(&state, &pipeline_ids, include_env).await?;
    serde_json::to_string_pretty(&pkg).map_err(|e| CommandError::Invalid(e.to_string()))
}

/// Paquet d'un pipeline destiné à être partagé avec d'autres personnes : sans réglages de la machine, et sans les
/// mémoires (des agents comme du pipeline), qui peuvent contenir des informations propres à leur auteur.
/// Renvoie le nom de fichier (sans extension) et le JSON.
pub(crate) async fn shareable(state: &AppState, pipeline_id: &str) -> CommandResult<(String, String)> {
    let mut pkg = build_package(state, &[pipeline_id.to_owned()], false).await?;
    for a in &mut pkg.agents {
        a.memories.clear();
    }
    for p in &mut pkg.pipelines {
        p.memory.clear();
    }
    let name = pkg.pipelines.first().map_or_else(|| "pipeline".to_owned(), |p| slug(&p.pipeline.name));
    Ok((name, serde_json::to_string_pretty(&pkg).map_err(|e| CommandError::Invalid(e.to_string()))?))
}

/// Écrit `<dest>/<pipeline>.agentforge.json` ; renvoie le chemin créé.
#[tauri::command]
pub async fn package_export(state: State<'_, AppState>, pipeline_ids: Vec<String>, include_env: bool, dest: String) -> CommandResult<Vec<String>> {
    let root = std::path::PathBuf::from(dest.trim());
    if dest.trim().is_empty() || !root.is_dir() {
        return Err(CommandError::Invalid(format!("le dossier de destination n'existe pas : {}", dest.trim())));
    }
    if pipeline_ids.is_empty() {
        return Err(CommandError::Invalid("choisissez au moins un pipeline".into()));
    }
    let pkg = build_package(&state, &pipeline_ids, include_env).await?;
    let base = if pkg.pipelines.len() == 1 { slug(&pkg.pipelines[0].pipeline.name) } else { "agentforge-export".to_owned() };
    let file = root.join(format!("{base}{EXTENSION}"));
    let json = serde_json::to_string_pretty(&pkg).map_err(|e| CommandError::Invalid(e.to_string()))?;
    tokio::fs::write(&file, json).await.map_err(|e| CommandError::Invalid(e.to_string()))?;
    Ok(vec![file.display().to_string()])
}

/// Fichiers-paquets désignés par `path` : le fichier lui-même, ou ceux d'un dossier.
pub fn find_packages(path: &std::path::Path) -> Vec<std::path::PathBuf> {
    if path.is_file() {
        return vec![path.to_path_buf()];
    }
    let Ok(rd) = std::fs::read_dir(path) else { return Vec::new() };
    let mut out: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.to_string_lossy().ends_with(EXTENSION)).collect();
    out.sort();
    out
}

fn unique(taken: &HashSet<String>, name: &str) -> String {
    if !taken.contains(&name.to_lowercase()) {
        return name.to_owned();
    }
    let mut n = 1;
    loop {
        let candidate = if n == 1 { format!("{name} (import)") } else { format!("{name} (import {n})") };
        if !taken.contains(&candidate.to_lowercase()) {
            return candidate;
        }
        n += 1;
    }
}

fn merge_by(existing: &mut Vec<Value>, incoming: Vec<Value>, key: &str) -> Vec<String> {
    let mut added = Vec::new();
    for item in incoming {
        let k = item.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        if k.is_empty() || existing.iter().any(|e| e.get(key).and_then(Value::as_str) == Some(k.as_str())) {
            continue;
        }
        added.push(k);
        existing.push(item);
    }
    added
}

/// Importe un paquet : tout est créé en double sécurité (jamais d'écrasement) ; les agents de même nom reçoivent « (import) ».
pub async fn import_package(state: &AppState, path: &std::path::Path, report: &mut ImportReport) -> CommandResult<()> {
    use forge_core::models::Skill as SkillModel;
    let text = tokio::fs::read_to_string(path).await.map_err(|e| CommandError::Invalid(format!("{} : {e}", path.display())))?;
    let pkg: Package = serde_json::from_str(&text).map_err(|e| CommandError::Invalid(format!("paquet illisible ({}) : {e}", path.display())))?;
    if pkg.format != FORMAT {
        return Err(CommandError::Invalid(format!("{} n'est pas un paquet AgentForge", path.display())));
    }
    if !report.formats.iter().any(|f| f == "AgentForge") {
        report.formats.push("AgentForge".into());
    }

    // Skills : un skill de même nom est réutilisé.
    let existing_skills = state.db.list_skills().await?;
    let mut skill_map: HashMap<String, String> = HashMap::new();
    for s in &pkg.skills {
        if let Some(found) = existing_skills.iter().find(|x| x.name.eq_ignore_ascii_case(&s.name)) {
            skill_map.insert(s.id.clone(), found.id.clone());
            report.skills_reused.push(s.name.clone());
        } else {
            let created = state.db.create_skill(&SkillModel { id: String::new(), agent_id: None, created_at: chrono::Utc::now(), ..s.clone() }).await?;
            skill_map.insert(s.id.clone(), created.id);
            report.skills_created.push(s.name.clone());
        }
    }

    // Agents : toujours créés à neuf, pour retrouver exactement la configuration exportée.
    let mut taken: HashSet<String> = state.db.list_agents().await?.into_iter().map(|a| a.name.to_lowercase()).collect();
    let mut agent_map: HashMap<String, String> = HashMap::new();
    for pa in &pkg.agents {
        let name = unique(&taken, &pa.agent.name);
        taken.insert(name.to_lowercase());
        let created = state
            .db
            .create_agent(&Agent { id: String::new(), name: name.clone(), created_at: chrono::Utc::now(), updated_at: chrono::Utc::now(), ..pa.agent.clone() })
            .await?;
        agent_map.insert(pa.agent.id.clone(), created.id.clone());
        report.agents_created.push(name);
        if let Some(tools) = &pa.tools {
            state.db.set_agent_tools(&created.id, Some(tools)).await?;
        }
        state.db.set_agent_connections(&created.id, &pa.connections).await?;
        for m in &pa.memories {
            state.db.add_memory(&created.id, m).await?;
        }
        for sid in &pa.skills {
            if let Some(new) = skill_map.get(sid) {
                state.db.assign_skill(&created.id, new).await?;
            }
        }
    }
    // Options : les délégations pointent vers les nouveaux identifiants.
    for pa in &pkg.agents {
        let Some(new_id) = agent_map.get(&pa.agent.id) else { continue };
        let mut options = pa.options.clone();
        options.delegates = options.delegates.iter().filter_map(|d| agent_map.get(d).cloned()).collect();
        state.db.set_agent_options(new_id, &options).await?;
    }

    // Pipelines
    let mut pipeline_names: HashSet<String> = state.db.list_pipelines().await?.into_iter().map(|p| p.name.to_lowercase()).collect();
    for pp in &pkg.pipelines {
        let name = unique(&pipeline_names, &pp.pipeline.name);
        pipeline_names.insert(name.to_lowercase());
        let created = state
            .db
            .create_pipeline(&Pipeline { id: String::new(), name: name.clone(), created_at: chrono::Utc::now(), ..pp.pipeline.clone() })
            .await?;
        for aid in &pp.agents {
            if let Some(new) = agent_map.get(aid) {
                state.db.add_pipeline_agent(&created.id, new).await?;
            }
        }
        for e in &pp.edges {
            if let (Some(f), Some(t)) = (agent_map.get(&e.from_agent_id), agent_map.get(&e.to_agent_id)) {
                state
                    .db
                    .add_edge(&PipelineEdge { id: String::new(), pipeline_id: created.id.clone(), from_agent_id: f.clone(), to_agent_id: t.clone(), ..e.clone() })
                    .await?;
            }
        }
        for (author, note) in &pp.memory {
            state.db.add_pipeline_memory(&created.id, note, author, None).await?;
        }
        for (name_, key) in PIPELINE_SETTINGS {
            let Some(mut v) = pp.settings.get(name_).cloned() else { continue };
            if name_ == "mode" {
                // L'agent dont l'orchestrateur reprend le modèle a un nouvel identifiant.
                if let Some(old) = v.get("model_from").and_then(Value::as_str).map(str::to_owned) {
                    v["model_from"] = agent_map.get(&old).map_or(Value::Null, |n| Value::String(n.clone()));
                }
            }
            state.db.set_setting(&format!("{key}:{}", created.id), &v).await?;
        }
        report.pipelines_created.push(name);
    }

    // Configuration globale : on ajoute ce qui manque, sans rien écraser.
    let mut servers = items(state.db.get_setting("mcp_servers").await?, "servers");
    let added = merge_by(&mut servers, pkg.mcp_servers.clone(), "name");
    if !added.is_empty() {
        state.db.set_setting("mcp_servers", &serde_json::json!({ "servers": servers })).await?;
        report.warnings.push(format!("Serveurs MCP ajoutés : {}. Vérifiez leurs variables d'environnement (jetons) dans Réglages.", added.join(", ")));
    }
    let mut conns = items(state.db.get_setting("connections").await?, "items");
    let added = merge_by(&mut conns, pkg.connections.clone(), "id");
    if !added.is_empty() {
        state.db.set_setting("connections", &serde_json::json!({ "items": conns })).await?;
        let names: Vec<String> = pkg.connections.iter().filter(|c| c.get("id").and_then(Value::as_str).is_some_and(|i| added.iter().any(|a| a == i))).map(|c| name_of(c).to_owned()).collect();
        report.warnings.push(format!("Connexions ajoutées : {}. Les jetons ne sont jamais exportés : saisissez-les à nouveau dans Réglages.", names.join(", ")));
    }
    if let Some(ws) = &pkg.workspace {
        let current = state.db.get_setting("workspace").await?;
        let has_path = current.as_ref().and_then(|c| c.get("path")).and_then(Value::as_str).is_some_and(|p| !p.trim().is_empty());
        let wanted = ws.get("path").and_then(Value::as_str).unwrap_or_default().to_owned();
        if !has_path && !wanted.is_empty() {
            state.db.set_setting("workspace", ws).await?;
            report.warnings.push(format!("Espace de travail réglé sur {wanted}."));
        } else if has_path && !wanted.is_empty() {
            report.warnings.push(format!("Espace de travail conservé (le paquet utilisait {wanted}) ; changez-le dans Réglages si besoin."));
        }
    }
    for (key, value) in [("sandbox", &pkg.sandbox), ("web", &pkg.web)] {
        if let Some(v) = value
            && state.db.get_setting(key).await?.is_none()
        {
            state.db.set_setting(key, v).await?;
        }
    }
    Ok(())
}

/// Un paquet trouvé dans un dossier (bibliothèque de pipelines).
#[derive(Serialize)]
pub struct PackageInfo {
    pub file: String,
    pub pipelines: Vec<String>,
    /// Description du premier pipeline du paquet.
    pub description: String,
    pub agents: usize,
    pub skills: usize,
    pub exported_at: String,
}

/// Liste les paquets `.agentforge.json` d'un dossier, sans rien importer.
#[tauri::command]
pub async fn package_list(dir: String) -> CommandResult<Vec<PackageInfo>> {
    let root = std::path::PathBuf::from(dir.trim());
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    Ok(describe(&find_packages(&root)).await)
}

/// Résumé de chaque fichier qui est bien un paquet AgentForge ; les autres sont ignorés.
pub(crate) async fn describe(files: &[std::path::PathBuf]) -> Vec<PackageInfo> {
    let mut out = Vec::new();
    for f in files {
        let Ok(text) = tokio::fs::read_to_string(f).await else { continue };
        let Ok(pkg) = serde_json::from_str::<Package>(&text) else { continue };
        if pkg.format != FORMAT {
            continue;
        }
        out.push(PackageInfo {
            file: f.display().to_string(),
            pipelines: pkg.pipelines.iter().map(|p| p.pipeline.name.clone()).collect(),
            description: pkg.pipelines.first().map(|p| p.pipeline.description.clone()).unwrap_or_default(),
            agents: pkg.agents.len(),
            skills: pkg.skills.len(),
            exported_at: pkg.exported_at,
        });
    }
    out
}
