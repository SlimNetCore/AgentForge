//! Déclenchement autonome des pipelines : polling Jira (et point d'entrée pour webhooks).
//!
//! Un webhook (ex. serveur axum côté `src-tauri`) appelle simplement
//! `Orchestrator::create_task` + `execute_task`, exactement comme le polling.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_connectors::tracker::{Issue, IssueTracker};
use serde::Deserialize;
use serde_json::Value;
use tokio::task::JoinHandle;

use crate::engine::Orchestrator;
use crate::error::OrchestratorResult;

fn default_interval() -> u64 {
    60
}

/// Déclencheur d'un pipeline, stocké en JSON dans `pipelines.trigger`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    Manual,
    JiraPoll {
        jql: String,
        #[serde(default = "default_interval")]
        interval_secs: u64,
    },
    /// Planification : toutes les `every_minutes` minutes et/ou chaque jour à `at` (« HH:MM », heure locale).
    Schedule {
        #[serde(default)]
        every_minutes: Option<u64>,
        #[serde(default)]
        at: Option<String>,
        /// Consigne passée au pipeline à chaque lancement.
        #[serde(default)]
        input: String,
    },
    /// Un fichier nouveau ou modifié dans `path` lance une exécution.
    FolderWatch { path: String },
    /// Lancement par requête HTTP (`POST /hook/<id>` en local, `POST /api/hooks/<id>` en mode serveur).
    Webhook {},
    /// Un message posté dans un canal Slack lance une exécution.
    Slack {
        channel: String,
        /// Mot ou expression exigé dans le message ; vide = tous les messages.
        #[serde(default)]
        keyword: String,
        /// Poster le résultat dans le fil du message.
        #[serde(default)]
        reply: bool,
    },
    /// Un e-mail reçu dans une boîte IMAP lance une exécution.
    Email {
        host: String,
        #[serde(default = "default_imap_port")]
        port: u16,
        user: String,
        #[serde(default = "default_folder")]
        folder: String,
        #[serde(default)]
        from_contains: String,
        #[serde(default)]
        subject_contains: String,
    },
}

fn default_imap_port() -> u16 {
    993
}

fn default_folder() -> String {
    "INBOX".into()
}

impl Trigger {
    /// JSON absent ou inconnu => déclenchement manuel uniquement.
    pub fn parse(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or(Self::Manual)
    }
}

pub struct Scheduler {
    orchestrator: Arc<Orchestrator>,
    tracker: Arc<dyn IssueTracker>,
    /// Granularité de la boucle ; l'intervalle effectif de chaque pipeline est `interval_secs`.
    tick: Duration,
}

fn task_input(issue: &Issue) -> String {
    format!("Ticket {} [{}] : {}\n\n{}", issue.key, issue.issue_type, issue.summary, issue.description)
}

impl Scheduler {
    pub fn new(orchestrator: Arc<Orchestrator>, tracker: Arc<dyn IssueTracker>, tick: Duration) -> Self {
        Self { orchestrator, tracker, tick }
    }

    /// Lance la boucle en arrière-plan ; `abort()` sur le handle l'arrête.
    pub fn spawn(self) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut last_poll = HashMap::new();
            let mut ticker = tokio::time::interval(self.tick);
            loop {
                ticker.tick().await;
                if let Err(e) = self.poll_once(&mut last_poll).await {
                    tracing::warn!(error = %e, "scheduler poll failed");
                }
            }
        })
    }

    /// Interroge les pipelines actifs dont l'intervalle est écoulé ; démarre une tâche par
    /// ticket jamais traité. Renvoie le nombre de tâches démarrées.
    pub async fn poll_once(&self, last_poll: &mut HashMap<String, Instant>) -> OrchestratorResult<usize> {
        let db = self.orchestrator.db();
        let mut started = 0;
        for pipeline in db.list_pipelines().await?.into_iter().filter(|p| p.enabled) {
            let Trigger::JiraPoll { jql, interval_secs } = Trigger::parse(&pipeline.trigger) else { continue };
            let due = last_poll.get(&pipeline.id).is_none_or(|t| t.elapsed() >= Duration::from_secs(interval_secs));
            if !due {
                continue;
            }
            last_poll.insert(pipeline.id.clone(), Instant::now());

            let issues = match self.tracker.search(&jql, 50).await {
                Ok(i) => i,
                Err(e) => {
                    tracing::warn!(pipeline = %pipeline.name, error = %e, "jira poll failed");
                    continue;
                }
            };
            for issue in issues {
                // Dédup : un ticket déjà pris en charge (réussi ou non) n'est pas relancé automatiquement.
                if db.task_exists_for_ref(&pipeline.id, &issue.key).await? {
                    continue;
                }
                let task = self
                    .orchestrator
                    .create_task(&pipeline.id, &issue.summary, Some(issue.key.clone()), &task_input(&issue))
                    .await?;
                let orch = self.orchestrator.clone();
                tokio::spawn(async move {
                    if let Err(e) = orch.execute_task(&task).await {
                        tracing::error!(task = %task.id, error = %e, "task execution error");
                    }
                });
                started += 1;
            }
        }
        Ok(started)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_triggers() {
        assert_eq!(
            Trigger::parse(&json!({"type": "jira_poll", "jql": "project = X"})),
            Trigger::JiraPoll { jql: "project = X".into(), interval_secs: 60 }
        );
        assert_eq!(Trigger::parse(&json!({})), Trigger::Manual);
        assert_eq!(Trigger::parse(&json!({"type": "manual"})), Trigger::Manual);
    }
}

#[cfg(test)]
mod trigger_tests {
    use super::*;

    #[test]
    fn slack_and_email_triggers_are_read_with_their_defaults() {
        let slack = Trigger::parse(&serde_json::json!({ "type": "slack", "channel": "C1" }));
        assert_eq!(slack, Trigger::Slack { channel: "C1".into(), keyword: String::new(), reply: false });
        let email = Trigger::parse(&serde_json::json!({ "type": "email", "host": "imap.exemple.fr", "user": "moi@exemple.fr" }));
        assert_eq!(email, Trigger::Email { host: "imap.exemple.fr".into(), port: 993, user: "moi@exemple.fr".into(), folder: "INBOX".into(), from_contains: String::new(), subject_contains: String::new() });
        assert_eq!(Trigger::parse(&serde_json::json!({ "type": "inconnu" })), Trigger::Manual);
    }
}
