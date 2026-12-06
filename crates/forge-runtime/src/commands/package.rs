//! Paquet AgentForge : un fichier JSON qui contient TOUT ce qu'il faut pour rejouer un pipeline dans la plateforme :
//! agents (modèle, instructions, outils, options, mémoire, connexions), skills, liens, réglages du pipeline (paramètres,
//! mode, objectif, évaluation), serveurs MCP, connexions, espace de travail, accès web et bac à sable.
//! Les secrets du trousseau (clés API, jetons) ne sortent jamais de la machine.

use std::collections::{HashMap, HashSet};

use forge_core::models::{Agent, AgentOptions, Pipeline, PipelineEdge, Skill, SkillStatus};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::commands::pipelines::ImportReport;
use crate::commands::error::{CommandError, CommandResult};
use crate::Runtime;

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

async fn build_package(state: &Runtime, pipeline_ids: &[String], include_env: bool) -> CommandResult<Package> {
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
pub async fn package_preview(state: &Runtime, pipeline_ids: Vec<String>, include_env: bool) -> CommandResult<String> {
    let pkg = build_package(state, &pipeline_ids, include_env).await?;
    serde_json::to_string_pretty(&pkg).map_err(|e| CommandError::Invalid(e.to_string()))
}

/// Paquet d'un pipeline destiné à être partagé avec d'autres personnes : sans réglages de la machine, et sans les
/// mémoires (des agents comme du pipeline), qui peuvent contenir des informations propres à leur auteur.
/// Renvoie le nom de fichier (sans extension) et le JSON.
pub(crate) async fn shareable(state: &Runtime, pipeline_id: &str) -> CommandResult<(String, String)> {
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
pub async fn package_export(state: &Runtime, pipeline_ids: Vec<String>, include_env: bool, dest: String) -> CommandResult<Vec<String>> {
    let root = std::path::PathBuf::from(dest.trim());
    if dest.trim().is_empty() || !root.is_dir() {
        return Err(CommandError::Invalid(format!("le dossier de destination n'existe pas : {}", dest.trim())));
    }
    if pipeline_ids.is_empty() {
        return Err(CommandError::Invalid("choisissez au moins un pipeline".into()));
    }
    let pkg = build_package(state, &pipeline_ids, include_env).await?;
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

/// Nom libre : « X (import) » pour un import de fichier, « X (2) », « X (3)… » pour un import sur un espace d'équipe.
fn unique(taken: &HashSet<String>, name: &str, numbered: bool) -> String {
    if !taken.contains(&name.to_lowercase()) {
        return name.to_owned();
    }
    let mut n = 1;
    loop {
        let candidate = match (numbered, n) {
            (true, n) => format!("{name} ({})", n + 1),
            (false, 1) => format!("{name} (import)"),
            (false, n) => format!("{name} (import {n})"),
        };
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
pub async fn import_package(state: &Runtime, path: &std::path::Path, report: &mut ImportReport) -> CommandResult<()> {
    let text = tokio::fs::read_to_string(path).await.map_err(|e| CommandError::Invalid(format!("{} : {e}", path.display())))?;
    let pkg: Package = serde_json::from_str(&text).map_err(|e| CommandError::Invalid(format!("paquet illisible ({}) : {e}", path.display())))?;
    if pkg.format != FORMAT {
        return Err(CommandError::Invalid(format!("{} n'est pas un paquet AgentForge", path.display())));
    }
    import_parsed(state, pkg, report, false, &mut Created::default()).await
}

/// Ce qu'un import a créé, pour le défaire en cas d'échec.
#[derive(Default)]
struct Created {
    skills: Vec<String>,
    agents: Vec<String>,
    pipelines: Vec<String>,
}

/// `shared` : import sur un espace d'équipe (noms numérotés, aucun réglage global touché).
async fn import_parsed(state: &Runtime, pkg: Package, report: &mut ImportReport, shared: bool, created_ids: &mut Created) -> CommandResult<()> {
    use forge_core::models::Skill as SkillModel;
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
            created_ids.skills.push(created.id.clone());
            skill_map.insert(s.id.clone(), created.id);
            report.skills_created.push(s.name.clone());
        }
    }

    // Agents : toujours créés à neuf, pour retrouver exactement la configuration exportée.
    let mut taken: HashSet<String> = state.db.list_agents().await?.into_iter().map(|a| a.name.to_lowercase()).collect();
    let mut agent_map: HashMap<String, String> = HashMap::new();
    for pa in &pkg.agents {
        let name = unique(&taken, &pa.agent.name, shared);
        taken.insert(name.to_lowercase());
        let created = state
            .db
            .create_agent(&Agent { id: String::new(), name: name.clone(), created_at: chrono::Utc::now(), updated_at: chrono::Utc::now(), ..pa.agent.clone() })
            .await?;
        created_ids.agents.push(created.id.clone());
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
        let name = unique(&pipeline_names, &pp.pipeline.name, shared);
        pipeline_names.insert(name.to_lowercase());
        let created = state
            .db
            .create_pipeline(&Pipeline { id: String::new(), name: name.clone(), created_at: chrono::Utc::now(), ..pp.pipeline.clone() })
            .await?;
        created_ids.pipelines.push(created.id.clone());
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

    // Un import sur un espace d'équipe n'apporte que le pipeline : la configuration globale (serveurs MCP, connexions,
    // espace de travail) reste l'affaire des administrateurs.
    if shared {
        if !pkg.mcp_servers.is_empty() || !pkg.connections.is_empty() {
            report.warnings.push("Les serveurs MCP et connexions du paquet n'ont pas été importés : un administrateur les ajoute dans Paramètres, avec leurs jetons.".into());
        }
        return Ok(());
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

/// Le pipeline sous forme de paquet à publier ailleurs : sans secret, sans mémoire (des agents comme du pipeline) et
/// sans réglage de la machine (espace de travail, bac à sable, accès web).
pub async fn pipeline_export_data(state: &Runtime, pipeline_id: String) -> CommandResult<Value> {
    let mut pkg = build_package(state, &[pipeline_id], false).await?;
    pkg.agents.iter_mut().for_each(|a| a.memories.clear());
    pkg.pipelines.iter_mut().for_each(|p| p.memory.clear());
    (pkg.workspace, pkg.sandbox, pkg.web) = (None, None, None);
    serde_json::to_value(&pkg).map_err(|e| CommandError::Invalid(e.to_string()))
}

const MAX_IMPORT_PIPELINES: usize = 20;
const MAX_IMPORT_AGENTS: usize = 200;

/// Importe un paquet reçu en mémoire (publication d'un pipeline local vers l'espace). Tout est créé à neuf, sous de
/// nouveaux identifiants, sans jamais écraser : un nom pris reçoit « (2) ». Tout ou rien : si une étape échoue, ce qui
/// avait déjà été créé est retiré.
pub async fn pipeline_import_data(state: &Runtime, package: Value) -> CommandResult<ImportReport> {
    let pkg: Package = serde_json::from_value(package).map_err(|e| CommandError::Invalid(format!("paquet illisible : {e}")))?;
    if pkg.format != FORMAT {
        return Err(CommandError::Invalid("ce n'est pas un paquet AgentForge".into()));
    }
    if pkg.pipelines.is_empty() || pkg.pipelines.len() > MAX_IMPORT_PIPELINES || pkg.agents.len() > MAX_IMPORT_AGENTS {
        return Err(CommandError::Invalid(format!("un import compte de 1 à {MAX_IMPORT_PIPELINES} pipelines et au plus {MAX_IMPORT_AGENTS} agents")));
    }
    let mut report = ImportReport { formats: vec!["AgentForge".into()], agents_created: vec![], agents_reused: vec![], skills_created: vec![], skills_reused: vec![], pipelines_created: vec![], warnings: vec![] };
    let mut created = Created::default();
    if let Err(e) = import_parsed(state, pkg, &mut report, true, &mut created).await {
        // Défaire dans l'ordre inverse de la création ; on continue même si un retrait échoue.
        for id in created.pipelines.iter().rev() {
            let _ = state.db.delete_pipeline(id).await;
        }
        for id in created.agents.iter().rev() {
            let _ = state.db.delete_agent(id).await;
        }
        for id in created.skills.iter().rev() {
            let _ = state.db.delete_skill(id).await;
        }
        return Err(e);
    }
    Ok(report)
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use serde_json::json;

    use super::*;
    use crate::commands::caller::{Caller, Role};
    use crate::commands::dispatch::dispatch;

    fn who(role: Role) -> Caller {
        Caller { user_id: Some("u1".into()), name: "Sara".into(), role, team: true, client: None }
    }

    async fn runtime() -> (Runtime, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Runtime::init(dir.path()).await.unwrap(), dir)
    }

    fn agent(name: &str) -> Agent {
        serde_json::from_value(json!({ "id": "", "name": name, "role": "dev", "system_prompt": "Instructions", "provider": "ollama", "model": "m", "temperature": 0.0, "max_iterations": 1, "pos_x": 0.0, "pos_y": 0.0, "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z" })).unwrap()
    }

    /// Un pipeline « Support » : deux agents reliés, avec tout ce qui ne doit pas sortir de la machine.
    async fn seed(rt: &Runtime) -> String {
        let (a, b) = (rt.db.create_agent(&agent("Rédacteur")).await.unwrap(), rt.db.create_agent(&agent("Relecteur")).await.unwrap());
        let pipeline: Pipeline = serde_json::from_value(json!({ "id": "", "name": "Support", "description": "d", "enabled": true, "trigger": null, "created_at": "2026-01-01T00:00:00Z" })).unwrap();
        let p = rt.db.create_pipeline(&pipeline).await.unwrap();
        for id in [&a.id, &b.id] {
            rt.db.add_pipeline_agent(&p.id, id).await.unwrap();
        }
        let edge: PipelineEdge = serde_json::from_value(json!({ "id": "", "pipeline_id": p.id, "from_agent_id": a.id, "to_agent_id": b.id, "kind": "delegation", "max_iterations": 1 })).unwrap();
        rt.db.add_edge(&edge).await.unwrap();
        rt.db.add_memory(&a.id, "NOTE-PRIVEE-AGENT").await.unwrap();
        rt.db.add_pipeline_memory(&p.id, "NOTE-PRIVEE-PIPELINE", "Vous", None).await.unwrap();
        rt.db.set_setting("mcp_servers", &json!({ "servers": [{ "name": "gh", "command": "x", "args": [], "env": { "TOKEN": "SECRET-XYZ" } }] })).await.unwrap();
        rt.db.set_setting("workspace", &json!({ "path": "C:/Users/moi/travail" })).await.unwrap();
        rt.db.set_setting("web", &json!({ "allow": ["interne.example"] })).await.unwrap();
        p.id
    }

    async fn counts(rt: &Runtime) -> (usize, usize, usize) {
        (rt.db.list_agents().await.unwrap().len(), rt.db.list_pipelines().await.unwrap().len(), rt.db.list_skills().await.unwrap().len())
    }

    #[tokio::test]
    async fn export_data_holds_no_secret_and_nothing_of_the_machine() {
        let (rt, _d) = runtime().await;
        let id = seed(&rt).await;
        let data = dispatch(&rt, &who(Role::Viewer), "pipeline_export_data", json!({ "pipelineId": id }), None).await.unwrap();
        assert_eq!(data["format"], FORMAT);
        let text = data.to_string();
        for forbidden in ["SECRET-XYZ", "C:/Users/moi/travail", "NOTE-PRIVEE-AGENT", "NOTE-PRIVEE-PIPELINE", "interne.example"] {
            assert!(!text.contains(forbidden), "{forbidden} ne doit pas sortir");
        }
        assert_eq!(data["agents"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn import_data_remakes_ids_and_keeps_edges() {
        let (src, _d1) = runtime().await;
        let id = seed(&src).await;
        let data = dispatch(&src, &who(Role::Admin), "pipeline_export_data", json!({ "pipelineId": id }), None).await.unwrap();
        let (dst, _d2) = runtime().await;
        let report = dispatch(&dst, &who(Role::Editor), "pipeline_import_data", json!({ "package": data }), None).await.unwrap();
        assert_eq!(report["pipelines_created"], json!(["Support"]));
        assert_eq!(report["agents_created"].as_array().unwrap().len(), 2);
        let pipelines = dst.db.list_pipelines().await.unwrap();
        assert_eq!(pipelines.len(), 1);
        assert_ne!(pipelines[0].id, id, "nouvel identifiant");
        let edges = dst.db.list_edges(&pipelines[0].id).await.unwrap();
        let members = dst.db.list_pipeline_agents(&pipelines[0].id).await.unwrap();
        assert_eq!(edges.len(), 1);
        assert!(members.contains(&edges[0].from_agent_id) && members.contains(&edges[0].to_agent_id), "les liens suivent les nouveaux agents");
        assert!(dst.db.get_setting("workspace").await.unwrap().is_none() && dst.db.get_setting("mcp_servers").await.unwrap().is_none(), "aucun réglage global n'est importé");
    }

    #[tokio::test]
    async fn import_data_never_overwrites_a_pipeline_with_the_same_name() {
        let (rt, _d) = runtime().await;
        let id = seed(&rt).await;
        let data = dispatch(&rt, &who(Role::Admin), "pipeline_export_data", json!({ "pipelineId": id }), None).await.unwrap();
        let first = dispatch(&rt, &who(Role::Editor), "pipeline_import_data", json!({ "package": data }), None).await.unwrap();
        let second = dispatch(&rt, &who(Role::Editor), "pipeline_import_data", json!({ "package": data }), None).await.unwrap();
        assert_eq!(first["pipelines_created"], json!(["Support (2)"]));
        assert_eq!(second["pipelines_created"], json!(["Support (3)"]));
        assert_eq!(first["agents_created"], json!(["Rédacteur (2)", "Relecteur (2)"]));
        assert_eq!(rt.db.get_pipeline(&id).await.unwrap().name, "Support", "l'original n'a pas bougé");
        assert_eq!(counts(&rt).await, (6, 3, 0));
    }

    #[tokio::test]
    async fn import_data_is_all_or_nothing() {
        let (rt, _d) = runtime().await;
        let id = seed(&rt).await;
        let before = counts(&rt).await;
        let mut data = dispatch(&rt, &who(Role::Admin), "pipeline_export_data", json!({ "pipelineId": id }), None).await.unwrap();
        // Un lien en double : refusé par la base, après que les agents et le pipeline ont été créés.
        let edge = data["pipelines"][0]["edges"][0].clone();
        data["pipelines"][0]["edges"].as_array_mut().unwrap().push(edge);
        let failed = dispatch(&rt, &who(Role::Editor), "pipeline_import_data", json!({ "package": data }), None).await;
        assert!(failed.is_err());
        assert_eq!(counts(&rt).await, before, "rien n'est resté de l'import raté");
        // Un paquet qui n'en est pas un : rien non plus.
        assert!(dispatch(&rt, &who(Role::Editor), "pipeline_import_data", json!({ "package": { "format": "autre" } }), None).await.is_err());
        assert_eq!(counts(&rt).await, before);
    }

    #[tokio::test]
    async fn import_data_is_allowed_on_a_team_space_for_editors_only() {
        let (rt, _d) = runtime().await;
        let id = seed(&rt).await;
        let data = dispatch(&rt, &who(Role::Admin), "pipeline_export_data", json!({ "pipelineId": id }), None).await.unwrap();
        for role in [Role::Viewer, Role::Operator] {
            let r = dispatch(&rt, &who(role), "pipeline_import_data", json!({ "package": data }), None).await;
            assert!(matches!(r, Err(CommandError::Forbidden(_))), "{role:?}");
        }
        assert!(dispatch(&rt, &who(Role::Editor), "pipeline_import_data", json!({ "package": data }), None).await.is_ok());
        // Une boîte aux lettres surveillée ne se choisit qu'entre administrateurs : un paquet ne la contourne pas.
        let mut mailbox = data.clone();
        mailbox["pipelines"][0]["pipeline"]["trigger"] = json!({ "type": "email", "host": "imap.exemple.fr", "user": "x", "folder": "INBOX" });
        let refused = dispatch(&rt, &who(Role::Editor), "pipeline_import_data", json!({ "package": mailbox }), None).await;
        assert!(matches!(refused, Err(CommandError::Forbidden(_))), "{refused:?}");
        assert!(dispatch(&rt, &who(Role::Admin), "pipeline_import_data", json!({ "package": mailbox }), None).await.is_ok());
    }
}
