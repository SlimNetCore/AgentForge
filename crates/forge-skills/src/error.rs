use thiserror::Error;

#[derive(Debug, Error)]
pub enum SkillError {
    #[error("invalid SKILL.md: {0}")]
    Manifest(String),
    #[error(transparent)]
    Core(#[from] forge_core::CoreError),
    #[error(transparent)]
    Db(#[from] forge_db::DbError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type SkillResult<T> = Result<T, SkillError>;
