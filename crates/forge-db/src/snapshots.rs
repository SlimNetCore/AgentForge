//! Versions d'un pipeline : photographie complète (structure, réglages, configuration des agents),
//! restauration, et lien entre chaque exécution et la version qui l'a produite.

use forge_core::models::{Agent, AgentOptions, Pipeline, PipelineEdge, Version};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::Row;

use crate::{Db, DbResult};

/// Réglages du pipeline enregistrés dans une version : (nom dans la version, préfixe de la clé de réglage).
/// Le jeu de tests (`eval`) n'en fait pas partie : il sert à comparer les versions, pas à les définir.
pub const PIPELINE_SETTINGS: [(&str, &str); 4] = [("params", "pipeline_params"), ("goal", "pipeline_goal"), ("mode", "pipeline_mode"), ("guardrails", "guardrails")];

/// Configuration d'un agent telle qu'elle était dans la version.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSnapshot {
    pub agent: Agent,
    /// `None` = tous les outils.
    pub tools: Option<Vec<String>>,
    #[serde(default)]
    pub connections: Vec<String>,
    #[serde(default)]
    pub options: AgentOptions,
    /// Identifiants des skills attribués.
    #[serde(default)]
    pub skills: Vec<String>,
}

/// Contenu d'une version de pipeline. Les anciennes versions n'ont que la structure (`agents` et `settings` vides).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineSnapshot {
    pub pipeline: Pipeline,
    pub agent_ids: Vec<String>,
    pub edges: Vec<PipelineEdge>,
    #[serde(default)]
    pub agents: Vec<AgentSnapshot>,
    #[serde(default)]
    pub settings: Map<String, Value>,
}

/// Exécutions d'une version.
#[derive(Debug, Clone, Default, Serialize)]
pub struct VersionRuns {
    pub version_id: String,
    pub runs: i64,
    pub succeeded: i64,
    pub failed: i64,
}

/// Version utilisée par une exécution.
#[derive(Debug, Clone, Serialize)]
pub struct TaskVersion {
    pub version_id: String,
    pub number: i64,
    /// Vide si la version a été purgée depuis.
    pub label: String,
}

impl Db {
    /// État actuel du pipeline. La position des agents et les dates ne comptent pas : déplacer un nœud ne
    /// crée pas de version.
    pub async fn pipeline_snapshot(&self, pipeline_id: &str) -> DbResult<PipelineSnapshot> {
        // Le numéro de version n'est pas un réglage : il ne fait pas partie de l'état comparé.
        let pipeline = Pipeline { version: 0, ..self.get_pipeline(pipeline_id).await? };
        let mut agent_ids = self.list_pipeline_agents(pipeline_id).await?;
        agent_ids.sort();
        let mut edges = self.list_edges(pipeline_id).await?;
        edges.sort_by(|a, b| (&a.from_agent_id, &a.to_agent_id, &a.id).cmp(&(&b.from_agent_id, &b.to_agent_id, &b.id)));
        let mut agents = Vec::new();
        for id in &agent_ids {
            let Ok(agent) = self.get_agent(id).await else { continue };
            let mut skills: Vec<String> = self.skills_for_agent(id).await?.into_iter().map(|s| s.id).collect();
            skills.sort();
            agents.push(AgentSnapshot {
                agent: Agent { pos_x: 0.0, pos_y: 0.0, updated_at: agent.created_at, version: 0, ..agent },
                tools: self.agent_tools(id).await?,
                connections: self.agent_connection_ids(id).await?,
                options: self.agent_options(id).await?,
                skills,
            });
        }
        let mut settings = Map::new();
        for (name, key) in PIPELINE_SETTINGS {
            if let Some(v) = self.get_setting(&format!("{key}:{pipeline_id}")).await? {
                settings.insert(name.into(), v);
            }
        }
        Ok(PipelineSnapshot { pipeline, agent_ids, edges, agents, settings })
    }

    /// Enregistre l'état actuel du pipeline comme version (ou renvoie la dernière si rien n'a changé).
    pub async fn save_pipeline_version(&self, pipeline_id: &str, label: &str) -> DbResult<Version> {
        let json = serde_json::to_string(&self.pipeline_snapshot(pipeline_id).await?)?;
        self.save_version("pipeline", pipeline_id, label, &json).await
    }

    /// Note la version du pipeline qu'une exécution utilise (créée au besoin).
    pub async fn record_task_version(&self, task_id: &str, pipeline_id: &str) -> DbResult<Version> {
        let v = self.save_pipeline_version(pipeline_id, "").await?;
        sqlx::query("INSERT OR REPLACE INTO task_versions (task_id, version_id, number) VALUES (?, ?, ?)")
            .bind(task_id)
            .bind(&v.id)
            .bind(v.number)
            .execute(self.pool())
            .await?;
        Ok(v)
    }

    pub async fn task_version(&self, task_id: &str) -> DbResult<Option<TaskVersion>> {
        let row = sqlx::query(
            "SELECT tv.version_id AS version_id, tv.number AS number, COALESCE(v.label, '') AS label \
             FROM task_versions tv LEFT JOIN versions v ON v.id = tv.version_id WHERE tv.task_id = ?",
        )
        .bind(task_id)
        .fetch_optional(self.pool())
        .await?;
        row.map(|r| Ok(TaskVersion { version_id: r.try_get("version_id")?, number: r.try_get("number")?, label: r.try_get("label")? })).transpose()
    }

    /// Exécutions et résultats de chaque version d'un pipeline.
    pub async fn version_runs(&self, pipeline_id: &str) -> DbResult<Vec<VersionRuns>> {
        let rows = sqlx::query(
            "SELECT tv.version_id AS version_id, COUNT(*) AS runs, \
             SUM(CASE WHEN t.status = 'succeeded' THEN 1 ELSE 0 END) AS succeeded, \
             SUM(CASE WHEN t.status = 'failed' THEN 1 ELSE 0 END) AS failed \
             FROM task_versions tv JOIN tasks t ON t.id = tv.task_id WHERE t.pipeline_id = ? GROUP BY tv.version_id",
        )
        .bind(pipeline_id)
        .fetch_all(self.pool())
        .await?;
        rows.iter()
            .map(|r| Ok(VersionRuns { version_id: r.try_get("version_id")?, runs: r.try_get("runs")?, succeeded: r.try_get("succeeded")?, failed: r.try_get("failed")? }))
            .collect()
    }

    /// Remet le pipeline dans l'état de la version : structure, réglages et configuration des agents.
    /// Les agents supprimés depuis ne peuvent pas être rétablis : leurs noms sont renvoyés.
    pub async fn restore_pipeline_snapshot(&self, pipeline_id: &str, old: &PipelineSnapshot) -> DbResult<Vec<String>> {
        let current = self.get_pipeline(pipeline_id).await?;
        self.update_pipeline(&Pipeline { id: current.id.clone(), created_at: current.created_at, ..old.pipeline.clone() }).await?;
        for e in self.list_edges(pipeline_id).await? {
            self.delete_edge(&e.id).await?;
        }
        for a in self.list_pipeline_agents(pipeline_id).await? {
            self.remove_pipeline_agent(pipeline_id, &a).await?;
        }
        let existing: std::collections::HashMap<String, Agent> = self.list_agents().await?.into_iter().map(|a| (a.id.clone(), a)).collect();
        let mut missing = Vec::new();
        for id in &old.agent_ids {
            if existing.contains_key(id) {
                self.add_pipeline_agent(pipeline_id, id).await?;
            } else {
                missing.push(old.agents.iter().find(|a| &a.agent.id == id).map_or_else(|| "agent supprimé".to_owned(), |a| a.agent.name.clone()));
            }
        }
        for e in old.edges.iter().filter(|e| existing.contains_key(&e.from_agent_id) && existing.contains_key(&e.to_agent_id)) {
            self.add_edge(&PipelineEdge { id: String::new(), pipeline_id: pipeline_id.to_owned(), ..e.clone() }).await?;
        }
        // Configuration des agents : la position sur le canevas n'est pas un réglage, on garde l'actuelle.
        for snap in &old.agents {
            let Some(now) = existing.get(&snap.agent.id) else { continue };
            self.update_agent(&Agent { pos_x: now.pos_x, pos_y: now.pos_y, updated_at: chrono::Utc::now(), ..snap.agent.clone() }).await?;
            self.set_agent_tools(&snap.agent.id, snap.tools.as_deref()).await?;
            self.set_agent_connections(&snap.agent.id, &snap.connections).await?;
            self.set_agent_options(&snap.agent.id, &snap.options).await?;
            let assigned: Vec<String> = self.skills_for_agent(&snap.agent.id).await?.into_iter().map(|s| s.id).collect();
            for s in assigned.iter().filter(|s| !snap.skills.contains(s)) {
                self.unassign_skill(&snap.agent.id, s).await?;
            }
            for s in snap.skills.iter().filter(|s| !assigned.contains(s)) {
                // Un skill supprimé depuis ne peut pas être réattribué.
                if self.get_skill(s).await.is_ok() {
                    self.assign_skill(&snap.agent.id, s).await?;
                }
            }
        }
        // Réglages : seules les versions complètes en portent (les anciennes ne décrivent que la structure).
        if !old.agents.is_empty() || !old.settings.is_empty() {
            for (name, key) in PIPELINE_SETTINGS {
                let full = format!("{key}:{pipeline_id}");
                match old.settings.get(name) {
                    Some(v) => self.set_setting(&full, v).await?,
                    None => {
                        sqlx::query("DELETE FROM settings WHERE key = ?").bind(&full).execute(self.pool()).await?;
                    }
                }
            }
        }
        Ok(missing)
    }
}
