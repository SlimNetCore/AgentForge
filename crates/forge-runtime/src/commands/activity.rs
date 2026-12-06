//! Fil d'activité : enregistrement (par `dispatch`) et lecture. Jamais de contenu : auteur, action, nature et nom de l'objet.

use forge_db::activity::{ActivityEntry, NewActivity};
use forge_orchestrator::events::BusEvent;

use crate::commands::error::CommandResult;
use crate::Runtime;

/// Deux enregistrements identiques (même auteur, action et objet) à moins de ce délai ne font qu'une ligne :
/// l'éditeur enregistre à chaque modification.
const COALESCE_SECS: i64 = 30;

/// Enregistre une action et la diffuse aux membres connectés.
pub async fn record(rt: &Runtime, entry: NewActivity) {
    if let Ok(last) = rt.db.activity_list(1, None).await
        && let Some(prev) = last.first()
        && prev.actor_id == entry.actor_id
        && prev.actor_name == entry.actor_name
        && prev.kind == entry.kind
        && prev.subject_id == entry.subject_id
        && (chrono::Utc::now() - prev.at).num_seconds() < COALESCE_SECS
    {
        return;
    }
    match rt.db.activity_add(&entry).await {
        Ok(e) => rt.bus.publish(BusEvent::Activity {
            id: e.id,
            at: e.at.to_rfc3339(),
            actor_id: e.actor_id,
            actor_name: e.actor_name,
            kind: e.kind,
            subject_type: e.subject_type,
            subject_id: e.subject_id,
            subject_name: e.subject_name,
            pipeline_id: e.pipeline_id,
        }),
        Err(e) => tracing::warn!(error = %e, "failed to record activity"),
    }
}

/// Objet d'une commande : (nature, identifiant, nom, pipeline concerné). Le nom reste vide si l'objet n'existe plus
/// (suppression) ou ne se nomme pas (réglage, membre).
pub async fn subject(rt: &Runtime, cmd: &str, entity: &str, id: Option<&str>, task_id: Option<&str>) -> (String, Option<String>, String, Option<String>) {
    if let Some(task) = task_id {
        let pipeline = rt.db.get_task(task).await.ok().and_then(|t| t.pipeline_id);
        let name = match &pipeline {
            Some(p) => rt.db.get_pipeline(p).await.map(|p| p.name).unwrap_or_default(),
            None => String::new(),
        };
        return ("task".into(), Some(task.to_owned()), name, pipeline);
    }
    let Some(id) = id else { return (entity.to_owned(), None, String::new(), None) };
    let (name, pipeline) = match entity {
        "pipeline" => (rt.db.get_pipeline(id).await.map(|p| p.name).unwrap_or_default(), Some(id.to_owned())),
        "agent" => (rt.db.get_agent(id).await.map(|a| a.name).unwrap_or_default(), None),
        "skill" => (rt.db.get_skill(id).await.map(|s| s.name).unwrap_or_default(), None),
        "knowledge" => (rt.db.get_knowledge_base(id).await.map(|k| k.name).unwrap_or_default(), None),
        _ => (String::new(), None),
    };
    let _ = cmd;
    (entity.to_owned(), Some(id.to_owned()), name, pipeline)
}

/// Les actions les plus récentes de l'espace, la plus récente d'abord ; `before` : identifiant d'une entrée.
pub async fn activity_list(state: &Runtime, limit: Option<i64>, before: Option<String>) -> CommandResult<Vec<ActivityEntry>> {
    Ok(state.db.activity_list(limit.unwrap_or(100), before.as_deref()).await?)
}

/// Nom du membre qui a lancé l'exécution (vide : déclencheur ou clé d'API).
pub async fn task_started_by(state: &Runtime, task_id: String) -> CommandResult<Option<String>> {
    Ok(state.db.task_started_by(&task_id).await?.filter(|n| !n.is_empty()))
}
