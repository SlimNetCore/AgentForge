use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("invalid JSON in column: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Core(#[from] forge_core::CoreError),
    /// Modifié par quelqu'un d'autre depuis la version que l'appelant avait lue.
    #[error("{entity} modified by someone else: {id}")]
    Conflict { entity: &'static str, id: String },
    #[error("{entity} not found: {id}")]
    NotFound { entity: &'static str, id: String },
}

pub type DbResult<T> = Result<T, DbError>;
