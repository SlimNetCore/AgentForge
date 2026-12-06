use forge_core::models::{EdgeKind, Pipeline, PipelineEdge, Task};
use serde::Serialize;
use serde_json::Value;

use crate::commands::error::{CommandError, CommandResult};
use crate::Runtime;

/// Pipeline avec ses nœuds (agents) et ses arêtes, pour le canevas.
#[derive(Debug, Serialize)]
pub struct PipelineDetail {
    pub pipeline: Pipeline,
    pub agent_ids: Vec<String>,
    pub edges: Vec<PipelineEdge>,
}

pub async fn pipeline_list(state: &Runtime) -> CommandResult<Vec<Pipeline>> {
    Ok(state.db.list_pipelines().await?)
}

pub async fn pipeline_detail(state: &Runtime, id: String) -> CommandResult<PipelineDetail> {
    Ok(PipelineDetail {
        pipeline: state.db.get_pipeline(&id).await?,
        agent_ids: state.db.list_pipeline_agents(&id).await?,
        edges: state.db.list_edges(&id).await?,
    })
}

pub async fn pipeline_create(
    state: &Runtime,
    name: String,
    description: String,
    trigger: Value,
) -> CommandResult<Pipeline> {
    let p = Pipeline { version: 1, id: String::new(), name, description, enabled: true, trigger, created_at: chrono::Utc::now() };
    Ok(state.db.create_pipeline(&p).await?)
}

pub async fn pipeline_update(state: &Runtime, pipeline: Pipeline) -> CommandResult<Pipeline> {
    Ok(state.db.update_pipeline(&pipeline).await?)
}

/// Comme `pipeline_update`, mais refuse l'enregistrement si le pipeline a changé depuis la version lue.
pub async fn pipeline_update_checked(state: &Runtime, pipeline: Pipeline) -> CommandResult<Pipeline> {
    state.db.update_pipeline_checked(&pipeline).await.map_err(|e| match e {
        forge_db::DbError::Conflict { .. } => crate::commands::agents::conflict("ce pipeline"),
        other => other.into(),
    })
}

pub async fn pipeline_delete(state: &Runtime, id: String) -> CommandResult<()> {
    Ok(state.db.delete_pipeline(&id).await?)
}

pub async fn pipeline_agent_add(state: &Runtime, pipeline_id: String, agent_id: String) -> CommandResult<()> {
    Ok(state.db.add_pipeline_agent(&pipeline_id, &agent_id).await?)
}

pub async fn pipeline_agent_remove(
    state: &Runtime,
    pipeline_id: String,
    agent_id: String,
) -> CommandResult<()> {
    Ok(state.db.remove_pipeline_agent(&pipeline_id, &agent_id).await?)
}

pub async fn edge_add(
    state: &Runtime,
    pipeline_id: String,
    from_agent_id: String,
    to_agent_id: String,
    kind: EdgeKind,
    max_iterations: i64,
    condition: Option<String>,
) -> CommandResult<PipelineEdge> {
    // Les deux extrémités deviennent membres du pipeline.
    state.db.add_pipeline_agent(&pipeline_id, &from_agent_id).await?;
    state.db.add_pipeline_agent(&pipeline_id, &to_agent_id).await?;
    let edge = PipelineEdge { id: String::new(), pipeline_id, from_agent_id, to_agent_id, kind, max_iterations, condition };
    Ok(state.db.add_edge(&edge).await?)
}

pub async fn edge_delete(state: &Runtime, id: String) -> CommandResult<()> {
    Ok(state.db.delete_edge(&id).await?)
}

/// Crée la tâche (renvoyée immédiatement) puis exécute le pipeline en arrière-plan ;
/// la progression arrive via les événements `forge:event`.
pub async fn pipeline_run(
    state: &Runtime,
    pipeline_id: String,
    title: String,
    input: String,
) -> CommandResult<Task> {
    let task = state.orchestrator.create_task(&pipeline_id, &title, None, &input).await?;
    let (orch, to_run) = (state.orchestrator.clone(), task.clone());
    tokio::spawn(async move {
        if let Err(e) = orch.execute_task(&to_run).await {
            tracing::error!(task = %to_run.id, error = %e, "task execution error");
        }
    });
    Ok(task)
}

/// Rassemble pipelines, agents, skills approuvés et arêtes pour l'export.
async fn export_bundles(state: &Runtime, pipeline_ids: &[String]) -> CommandResult<Vec<forge_skills::ExportPipeline>> {
    use forge_core::models::SkillStatus;
    let mut out = Vec::new();
    for pid in pipeline_ids {
        let pipeline = state.db.get_pipeline(pid).await?;
        let mut agents = Vec::new();
        for aid in state.db.list_pipeline_agents(pid).await? {
            let agent = state.db.get_agent(&aid).await?;
            let skills = state
                .db
                .skills_for_agent(&aid)
                .await?
                .into_iter()
                .filter(|s| s.status == SkillStatus::Approved)
                .collect();
            agents.push(forge_skills::ExportAgent { agent, skills });
        }
        out.push(forge_skills::ExportPipeline { pipeline, agents, edges: state.db.list_edges(pid).await? });
    }
    Ok(out)
}

/// Aperçu des fichiers générés pour un outil cible (rien n'est écrit sur le disque).
pub async fn pipeline_export_preview(
    state: &Runtime,
    pipeline_ids: Vec<String>,
    target: forge_skills::ExportTarget,
) -> CommandResult<Vec<forge_skills::ExportFile>> {
    Ok(forge_skills::build_export(target, &export_bundles(state, &pipeline_ids).await?))
}

/// Écrit les fichiers dans `dest` (racine du projet cible) ; renvoie les chemins créés.
pub async fn pipeline_export(
    state: &Runtime,
    pipeline_ids: Vec<String>,
    target: forge_skills::ExportTarget,
    dest: String,
) -> CommandResult<Vec<String>> {
    let root = std::path::PathBuf::from(dest.trim());
    if dest.trim().is_empty() || !root.is_dir() {
        return Err(CommandError::Invalid(format!("le dossier de destination n'existe pas : {}", dest.trim())));
    }
    let files = forge_skills::build_export(target, &export_bundles(state, &pipeline_ids).await?);
    let mut written = Vec::new();
    for f in files {
        // Chemins produits par `slug` : jamais de `..` ni de chemin absolu, mais on le vérifie.
        if f.path.split('/').any(|seg| seg == ".." || seg.is_empty()) || f.path.starts_with('/') {
            return Err(CommandError::Invalid(format!("chemin d'export invalide : {}", f.path)));
        }
        let full = root.join(&f.path);
        if let Some(dir) = full.parent() {
            tokio::fs::create_dir_all(dir).await.map_err(|e| CommandError::Invalid(e.to_string()))?;
        }
        tokio::fs::write(&full, f.content).await.map_err(|e| CommandError::Invalid(e.to_string()))?;
        written.push(full.display().to_string());
    }
    Ok(written)
}

/// Résultat d'un import de dossier agentique.
#[derive(Debug, Serialize)]
pub struct ImportReport {
    pub formats: Vec<String>,
    pub agents_created: Vec<String>,
    pub agents_reused: Vec<String>,
    pub skills_created: Vec<String>,
    pub skills_reused: Vec<String>,
    pub pipelines_created: Vec<String>,
    pub warnings: Vec<String>,
}

/// Importe un dossier contenant déjà une organisation `.claude/`, `.github/` ou `.opencode/` :
/// agents, skills et pipelines (déduits des commandes / prompts) sont créés dans AgentForge.
/// Un agent ou un skill de même nom existant est réutilisé, jamais écrasé.
pub async fn pipeline_import(state: &Runtime, dir: String) -> CommandResult<ImportReport> {
    use forge_core::models::{Agent, Skill, SkillOrigin, SkillStatus};
    use std::collections::HashMap;

    let root = std::path::PathBuf::from(dir.trim());
    if dir.trim().is_empty() || !root.exists() {
        return Err(CommandError::Invalid(format!("le dossier n'existe pas : {}", dir.trim())));
    }
    // Paquet AgentForge (fichier .agentforge.json ou dossier qui en contient) : import fidèle de toute la configuration.
    let packages = crate::commands::package::find_packages(&root);
    if !packages.is_empty() {
        let mut report = ImportReport {
            formats: vec![],
            agents_created: vec![],
            agents_reused: vec![],
            skills_created: vec![],
            skills_reused: vec![],
            pipelines_created: vec![],
            warnings: vec![],
        };
        for p in &packages {
            crate::commands::package::import_package(state, p, &mut report).await?;
        }
        return Ok(report);
    }
    let bundle = tokio::task::spawn_blocking(move || forge_skills::scan_dir(&root))
        .await
        .map_err(|e| CommandError::Invalid(e.to_string()))??;
    if bundle.agents.is_empty() && bundle.skills.is_empty() {
        return Err(CommandError::Invalid(
            "aucun agent ni skill trouvé : le dossier doit contenir .claude/, .github/ ou .opencode/ (agents/, skills/, commands/)".into(),
        ));
    }

    let mut report = ImportReport {
        formats: bundle.formats.clone(),
        agents_created: vec![],
        agents_reused: vec![],
        skills_created: vec![],
        skills_reused: vec![],
        pipelines_created: vec![],
        warnings: bundle.warnings.clone(),
    };

    // Skills
    let existing_skills = state.db.list_skills().await?;
    let mut skill_ids: HashMap<String, String> = HashMap::new();
    for s in &bundle.skills {
        if let Some(found) = existing_skills.iter().find(|x| x.name.eq_ignore_ascii_case(&s.name)) {
            skill_ids.insert(s.slug.clone(), found.id.clone());
            report.skills_reused.push(s.name.clone());
            continue;
        }
        let created = state
            .db
            .create_skill(&Skill {
                id: String::new(),
                name: s.name.clone(),
                description: s.description.clone(),
                content: s.content.clone(),
                origin: SkillOrigin::Static,
                status: SkillStatus::Approved,
                agent_id: None,
                created_at: chrono::Utc::now(),
            })
            .await?;
        skill_ids.insert(s.slug.clone(), created.id);
        report.skills_created.push(s.name.clone());
    }

    // Agents
    let existing_agents = state.db.list_agents().await?;
    let mut agent_ids: HashMap<String, String> = HashMap::new();
    // Disposition : une colonne par étape de la carte complète (plus long chemin depuis une entrée).
    let mut level: HashMap<String, usize> = bundle.agents.iter().map(|a| (a.slug.clone(), 0)).collect();
    if let Some(full) = bundle.pipelines.first() {
        for _ in 0..bundle.agents.len() {
            for (from, to, kind, _) in &full.edges {
                let base = level.get(from).copied().unwrap_or(0);
                let next = if kind.is_loop_like() { base } else { base + 1 };
                if let Some(l) = level.get_mut(to) {
                    *l = (*l).max(next);
                }
            }
        }
    }
    let mut rows: HashMap<usize, usize> = HashMap::new();
    for a in bundle.agents.iter() {
        let col = level.get(&a.slug).copied().unwrap_or(0);
        let row = *rows.entry(col).and_modify(|r| *r += 1).or_insert(0);
        let id = if let Some(found) = existing_agents.iter().find(|x| x.name.eq_ignore_ascii_case(&a.name)) {
            report.agents_reused.push(a.name.clone());
            found.id.clone()
        } else {
            let created = state
                .db
                .create_agent(&Agent { version: 1,
                    id: String::new(),
                    name: a.name.clone(),
                    role: a.role.clone(),
                    system_prompt: a.system_prompt.clone(),
                    provider: a.provider,
                    model: a.model.clone(),
                    temperature: 0.2,
                    max_iterations: a.max_iterations,
                    pos_x: 80.0 + col as f64 * 300.0,
                    pos_y: 80.0 + row as f64 * 190.0,
                    created_at: chrono::Utc::now(),
                    updated_at: chrono::Utc::now(),
                })
                .await?;
            report.agents_created.push(a.name.clone());
            created.id
        };
        for sk in &a.skills {
            match skill_ids.get(sk) {
                Some(sid) => state.db.assign_skill(&id, sid).await?,
                None => report.warnings.push(format!("{} : skill « {sk} » introuvable", a.name)),
            }
        }
        agent_ids.insert(a.slug.clone(), id);
    }

    // Pipelines
    let existing_pipelines = state.db.list_pipelines().await?;
    for p in &bundle.pipelines {
        let mut name = p.name.clone();
        if existing_pipelines.iter().any(|x| x.name.eq_ignore_ascii_case(&name)) {
            name = format!("{name} (import)");
        }
        let created = state
            .db
            .create_pipeline(&Pipeline { version: 1,
                id: String::new(),
                name: name.clone(),
                description: p.description.clone(),
                enabled: true,
                trigger: serde_json::json!({"type": "manual"}),
                created_at: chrono::Utc::now(),
            })
            .await?;
        for slug in &p.agents {
            if let Some(aid) = agent_ids.get(slug) {
                state.db.add_pipeline_agent(&created.id, aid).await?;
            }
        }
        for (from, to, kind, max) in &p.edges {
            if let (Some(f), Some(t)) = (agent_ids.get(from), agent_ids.get(to)) {
                state
                    .db
                    .add_edge(&PipelineEdge {
                        id: String::new(),
                        pipeline_id: created.id.clone(),
                        from_agent_id: f.clone(),
                        to_agent_id: t.clone(),
                        kind: *kind,
                        max_iterations: *max, condition: None,
                    })
                    .await?;
            }
        }
        report.pipelines_created.push(name);
    }
    Ok(report)
}
