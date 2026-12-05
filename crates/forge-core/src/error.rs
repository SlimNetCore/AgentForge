use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("secret store error: {0}")]
    Secret(String),
    #[error("secret not found: {0}")]
    SecretNotFound(String),
    #[error("invalid value for {field}: {value}")]
    InvalidEnum { field: &'static str, value: String },
    #[error("background task failed: {0}")]
    Join(String),
    #[error("LLM error: {0}")]
    Llm(String),
    /// Le fournisseur a refusé de répondre (filtre de sécurité) : ce n'est ni une panne ni une réponse vide.
    #[error(
        "le modèle a refusé de répondre (filtre de sécurité du fournisseur, catégorie : {0}). Ce n'est pas une panne de la \
         plateforme : reformulez la tâche ou les instructions de l'agent, ou choisissez un autre modèle pour cet agent."
    )]
    Refused(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
