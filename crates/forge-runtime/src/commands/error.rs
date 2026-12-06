use serde::{Serialize, Serializer};

/// Erreur renvoyée au frontend : sérialisée en simple chaîne.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error(transparent)]
    Db(#[from] forge_db::DbError),
    #[error(transparent)]
    Core(#[from] forge_core::CoreError),
    #[error(transparent)]
    Orchestrator(#[from] forge_orchestrator::OrchestratorError),
    #[error(transparent)]
    Connector(#[from] forge_connectors::ConnectorError),
    #[error("{0}")]
    Invalid(String),
    /// Le rôle de l'appelant ne permet pas cette commande.
    #[error("{0}")]
    Forbidden(String),
    #[error("commande inconnue : {0}")]
    Unknown(String),
    /// L'élément a été modifié entre-temps par quelqu'un d'autre.
    #[error("{0}")]
    Conflict(String),
    /// Commande fermée dans ce mode (espace d'équipe).
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Rag(#[from] forge_rag::RagError),
    #[error(transparent)]
    Skill(#[from] forge_skills::SkillError),
}

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type CommandResult<T> = Result<T, CommandError>;
