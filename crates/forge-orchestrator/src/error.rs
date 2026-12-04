use thiserror::Error;

#[derive(Debug, Error)]
pub enum OrchestratorError {
    #[error("invalid pipeline graph: {0}")]
    InvalidGraph(String),
    #[error("pipeline {0} is disabled")]
    Disabled(String),
    #[error("agent '{agent}' failed: {message}")]
    Agent { agent: String, message: String },
    #[error("review loop between '{author}' and '{reviewer}' not approved after {iterations} iteration(s)")]
    ReviewNotApproved { author: String, reviewer: String, iterations: usize },
    #[error(transparent)]
    Db(#[from] forge_db::DbError),
    #[error(transparent)]
    Core(#[from] forge_core::CoreError),
    #[error(transparent)]
    Skill(#[from] forge_skills::SkillError),
    #[error(transparent)]
    Connector(#[from] forge_connectors::ConnectorError),
    #[error("execution cancelled")]
    Cancelled,
    #[error("internal error: {0}")]
    Internal(String),
}

pub type OrchestratorResult<T> = Result<T, OrchestratorError>;
