//! Analyse des coûts pour le tableau de bord : où part l'argent, ce qui réussit, ce qui est économisé.

use std::collections::{BTreeMap, HashMap};

use chrono::Utc;
use serde::Serialize;
use sqlx::Row;

use crate::{Db, DbResult};

/// Consommation d'un agent dans un pipeline, un jour donné.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CostPoint {
    /// `AAAA-MM-JJ`.
    pub day: String,
    /// `None` : exécution hors pipeline (essai d'agent, assistant).
    pub pipeline_id: Option<String>,
    pub agent_id: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: Option<f64>,
}

/// Résultats d'un pipeline sur la période, et sur la période précédente de même durée (tendance).
#[derive(Debug, Clone, Default, Serialize)]
pub struct PipelineOutcome {
    pub pipeline_id: Option<String>,
    pub runs: i64,
    pub succeeded: i64,
    pub failed: i64,
    pub cancelled: i64,
    pub cost_usd: Option<f64>,
    pub prev_runs: i64,
    pub prev_succeeded: i64,
    pub prev_failed: i64,
    pub prev_cost_usd: Option<f64>,
}

/// Ce que le cache de prompt et la compaction d'historique ont évité de payer sur la période.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Savings {
    /// Jetons d'entrée (équivalent plein tarif) que le cache a évité de facturer.
    pub cache_tokens: i64,
    pub cache_usd: Option<f64>,
    pub compactions: i64,
    /// Jetons retirés de l'historique par les compactions : un minimum, chaque appel suivant en profite.
    pub compaction_tokens: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CostInsights {
    pub days: i64,
    pub points: Vec<CostPoint>,
    pub outcomes: Vec<PipelineOutcome>,
    pub savings: Savings,
}

/// « … (12000 → 4000 jetons environ … » : jetons retirés par une compaction, d'après le texte de l'étape.
fn compaction_saved(text: &str) -> i64 {
    let Some((before, after)) = text.split_once('→') else { return 0 };
    let digits_end = |s: &str| s.trim_end().rsplit(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<i64>().ok());
    let digits_start = |s: &str| s.trim_start().split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<i64>().ok());
    match (digits_end(before), digits_start(after)) {
        (Some(b), Some(a)) => (b - a).max(0),
        _ => 0,
    }
}

impl Db {
    /// Coûts, résultats et économies des `days` derniers jours.
    pub async fn cost_insights(&self, days: i64) -> DbResult<CostInsights> {
        let days = days.clamp(1, 366);
        let now = Utc::now();
        let (since, before) = (now - chrono::Duration::days(days), now - chrono::Duration::days(days * 2));

        let mut outcomes: HashMap<Option<String>, PipelineOutcome> = HashMap::new();
        for r in sqlx::query("SELECT pipeline_id, status, created_at FROM tasks WHERE created_at >= ?").bind(before).fetch_all(self.pool()).await? {
            let pid: Option<String> = r.try_get("pipeline_id")?;
            let status: String = r.try_get("status")?;
            let created: chrono::DateTime<Utc> = r.try_get("created_at")?;
            let o = outcomes.entry(pid.clone()).or_insert_with(|| PipelineOutcome { pipeline_id: pid, ..PipelineOutcome::default() });
            if created >= since {
                o.runs += 1;
                match status.as_str() {
                    "succeeded" => o.succeeded += 1,
                    "failed" => o.failed += 1,
                    "cancelled" => o.cancelled += 1,
                    _ => {}
                }
            } else {
                o.prev_runs += 1;
                match status.as_str() {
                    "succeeded" => o.prev_succeeded += 1,
                    "failed" => o.prev_failed += 1,
                    _ => {}
                }
            }
        }

        let mut points: BTreeMap<(String, Option<String>, String), CostPoint> = BTreeMap::new();
        let mut savings = Savings::default();
        for r in sqlx::query(
            "SELECT t.pipeline_id AS pid, s.agent_id AS agent_id, s.kind AS kind, s.created_at AS created, s.content AS content \
             FROM agent_steps s JOIN tasks t ON t.id = s.task_id WHERE s.kind IN ('usage', 'compaction') AND s.created_at >= ?",
        )
        .bind(before)
        .fetch_all(self.pool())
        .await?
        {
            let pid: Option<String> = r.try_get("pid")?;
            let created: chrono::DateTime<Utc> = r.try_get("created")?;
            let content: String = r.try_get("content")?;
            let kind: String = r.try_get("kind")?;
            if kind == "compaction" {
                if created >= since {
                    savings.compactions += 1;
                    savings.compaction_tokens += compaction_saved(&content);
                }
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) else { continue };
            let cost = v["cost_usd"].as_f64();
            if created < since {
                if let Some(c) = cost {
                    let o = outcomes.entry(pid.clone()).or_insert_with(|| PipelineOutcome { pipeline_id: pid, ..PipelineOutcome::default() });
                    o.prev_cost_usd = Some(o.prev_cost_usd.unwrap_or(0.0) + c);
                }
                continue;
            }
            savings.cache_tokens += v["cache_saved_tokens"].as_i64().unwrap_or(0);
            if let Some(c) = v["cache_saved_usd"].as_f64() {
                savings.cache_usd = Some(savings.cache_usd.unwrap_or(0.0) + c);
            }
            if let Some(c) = cost {
                let o = outcomes.entry(pid.clone()).or_insert_with(|| PipelineOutcome { pipeline_id: pid.clone(), ..PipelineOutcome::default() });
                o.cost_usd = Some(o.cost_usd.unwrap_or(0.0) + c);
            }
            let agent_id: String = r.try_get("agent_id")?;
            let day = created.format("%Y-%m-%d").to_string();
            let p = points.entry((day.clone(), pid.clone(), agent_id.clone())).or_insert_with(|| CostPoint { day, pipeline_id: pid, agent_id, ..CostPoint::default() });
            p.input_tokens += v["input_tokens"].as_i64().unwrap_or(0);
            p.output_tokens += v["output_tokens"].as_i64().unwrap_or(0);
            if let Some(c) = cost {
                p.cost_usd = Some(p.cost_usd.unwrap_or(0.0) + c);
            }
        }

        let mut outcomes: Vec<PipelineOutcome> = outcomes.into_values().collect();
        outcomes.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| a.pipeline_id.cmp(&b.pipeline_id)));
        Ok(CostInsights { days, points: points.into_values().collect(), outcomes, savings })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compaction_text_gives_the_tokens_removed() {
        assert_eq!(compaction_saved("Historique compacté : 12 anciens messages remplacés par un résumé (12000 → 4000 jetons environ, soit 67 % de moins)."), 8000);
        assert_eq!(compaction_saved("sans chiffres"), 0);
        assert_eq!(compaction_saved("(10 → 30 jetons"), 0);
    }

    #[tokio::test]
    async fn insights_split_the_current_and_previous_periods() -> DbResult<()> {
        let db = Db::open_in_memory().await?;
        let now = Utc::now();
        let task = |id: &'static str, status: &'static str, age_days: i64| {
            sqlx::query("INSERT INTO tasks (id, pipeline_id, agent_id, title, external_ref, status, input, created_at) VALUES (?, NULL, NULL, 't', NULL, ?, '{}', ?)")
                .bind(id)
                .bind(status)
                .bind(now - chrono::Duration::days(age_days))
        };
        task("t1", "succeeded", 1).execute(db.pool()).await?;
        task("t2", "failed", 2).execute(db.pool()).await?;
        task("t3", "succeeded", 10).execute(db.pool()).await?;
        let step = |id: &'static str, task: &'static str, kind: &'static str, content: &'static str, age_days: i64| {
            sqlx::query("INSERT INTO agent_steps (id, task_id, agent_id, seq, kind, name, content, is_error, created_at) VALUES (?, ?, 'a1', 1, ?, NULL, ?, 0, ?)")
                .bind(id)
                .bind(task)
                .bind(kind)
                .bind(content)
                .bind(now - chrono::Duration::days(age_days))
        };
        step("s1", "t1", "usage", r#"{"input_tokens":100,"output_tokens":20,"cost_usd":0.5,"cache_saved_tokens":900,"cache_saved_usd":0.1}"#, 1).execute(db.pool()).await?;
        step("s2", "t2", "usage", r#"{"input_tokens":50,"output_tokens":10,"cost_usd":0.25}"#, 1).execute(db.pool()).await?;
        step("s3", "t1", "compaction", "résumé (5000 → 2000 jetons environ)", 1).execute(db.pool()).await?;
        step("s4", "t3", "usage", r#"{"input_tokens":10,"output_tokens":10,"cost_usd":2.0}"#, 10).execute(db.pool()).await?;

        let i = db.cost_insights(7).await?;
        assert_eq!(i.outcomes.len(), 1);
        let o = &i.outcomes[0];
        assert_eq!((o.runs, o.succeeded, o.failed, o.prev_runs, o.prev_succeeded), (2, 1, 1, 1, 1));
        assert_eq!((o.cost_usd, o.prev_cost_usd), (Some(0.75), Some(2.0)));
        assert_eq!(i.points.len(), 1);
        assert_eq!((i.points[0].input_tokens, i.points[0].cost_usd), (150, Some(0.75)));
        assert_eq!((i.savings.cache_tokens, i.savings.cache_usd, i.savings.compactions, i.savings.compaction_tokens), (900, Some(0.1), 1, 3000));
        Ok(())
    }
}
