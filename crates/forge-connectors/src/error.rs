use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConnectorError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("API error (HTTP {status}): {body}")]
    Api { status: u16, body: String },
    #[error("unexpected API response: {0}")]
    BadResponse(String),
    #[error("git error: {0}")]
    Git(#[from] git2::Error),
    #[error("git: {0}")]
    GitOp(String),
    #[error("docker error: {0}")]
    Docker(#[from] bollard::errors::Error),
    #[error("sandbox: {0}")]
    Sandbox(String),
    #[error("invalid path: {0}")]
    Path(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("background task failed: {0}")]
    Join(String),
}

pub type ConnectorResult<T> = Result<T, ConnectorError>;
