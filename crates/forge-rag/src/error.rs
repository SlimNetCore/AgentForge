use thiserror::Error;

#[derive(Debug, Error)]
pub enum RagError {
    #[error(transparent)]
    Db(#[from] forge_db::DbError),
    #[error(transparent)]
    Core(#[from] forge_core::CoreError),
    #[error("sql error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Connector(#[from] forge_connectors::ConnectorError),
    #[error("embedding error: {0}")]
    Embedding(String),
    #[error("source error: {0}")]
    Source(String),
    #[error("invalid knowledge base id: {0}")]
    InvalidId(String),
    #[error("invalid source definition: {0}")]
    Json(#[from] serde_json::Error),
    #[error("background task failed: {0}")]
    Join(String),
}

pub type RagResult<T> = Result<T, RagError>;
