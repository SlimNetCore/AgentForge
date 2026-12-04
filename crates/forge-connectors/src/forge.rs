use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::ConnectorResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewPullRequest {
    pub title: String,
    pub description: String,
    pub source_branch: String,
    pub target_branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    /// `iid` GitLab ou numéro GitHub.
    pub id: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub author: String,
    pub body: String,
    /// `Some` pour un commentaire ligne par ligne.
    pub path: Option<String>,
    pub line: Option<u32>,
}

/// Forge Git (GitLab Merge Requests / GitHub Pull Requests) pour un dépôt donné.
#[async_trait]
pub trait GitForge: Send + Sync {
    async fn create_pull_request(&self, pr: &NewPullRequest) -> ConnectorResult<PullRequest>;
    /// Diff unifié de la PR/MR.
    async fn get_diff(&self, pr_id: &str) -> ConnectorResult<String>;
    async fn post_comment(&self, pr_id: &str, body: &str) -> ConnectorResult<()>;
    /// Commentaire sur une ligne du fichier (côté nouvelle version).
    async fn post_line_comment(&self, pr_id: &str, path: &str, line: u32, body: &str) -> ConnectorResult<()>;
    async fn list_comments(&self, pr_id: &str) -> ConnectorResult<Vec<ReviewComment>>;

    /// Contenu d'un dossier du dépôt distant (noms ; `/` final pour les dossiers). `reference` : branche, tag ou commit.
    async fn list_files(&self, _path: &str, _reference: Option<&str>) -> ConnectorResult<Vec<String>> {
        Err(crate::error::ConnectorError::BadResponse("la lecture du dépôt n'est pas prise en charge par cette forge".into()))
    }

    /// Contenu texte d'un fichier du dépôt distant.
    async fn read_file(&self, _path: &str, _reference: Option<&str>) -> ConnectorResult<String> {
        Err(crate::error::ConnectorError::BadResponse("la lecture du dépôt n'est pas prise en charge par cette forge".into()))
    }
}
