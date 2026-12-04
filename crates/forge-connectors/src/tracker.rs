use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::ConnectorResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub key: String,
    pub summary: String,
    pub description: String,
    pub status: String,
    pub issue_type: String,
}

/// Gestionnaire de tickets (implémenté pour Jira).
#[async_trait]
pub trait IssueTracker: Send + Sync {
    async fn get_issue(&self, key: &str) -> ConnectorResult<Issue>;
    /// Recherche par requête native (JQL pour Jira) : sprint, backlog…
    async fn search(&self, query: &str, max_results: u32) -> ConnectorResult<Vec<Issue>>;
    /// Passe le ticket au statut dont la transition porte ce nom (insensible à la casse).
    async fn transition(&self, key: &str, status: &str) -> ConnectorResult<()>;
    async fn add_comment(&self, key: &str, body: &str) -> ConnectorResult<()>;
    async fn create_subtask(&self, parent_key: &str, summary: &str, description: &str) -> ConnectorResult<Issue>;
}
