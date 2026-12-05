//! Connecteurs entreprise : Jira, GitLab, GitHub, Git local, workspace sécurisé,
//! sandbox Docker, et outils exposés aux agents.

pub mod confluence;
pub mod docker;
pub mod error;
pub mod forge;
pub mod git;
mod harness_tools;
pub mod github;
pub mod gitlab;
mod http;
pub mod jira;
pub mod mcp;
pub mod media;
pub mod sources;
pub mod tools;
pub mod web;
pub mod tracker;
pub mod workspace;

pub use error::{ConnectorError, ConnectorResult};
pub use forge::{GitForge, NewPullRequest, PullRequest, ReviewComment};
pub use tracker::{Issue, IssueTracker};
