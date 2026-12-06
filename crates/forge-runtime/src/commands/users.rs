//! Membres de l'espace d'équipe : comptes, rôles, mots de passe.

use forge_db::users::User;

use crate::auth;
use crate::commands::caller::{Caller, Role};
use crate::commands::error::{CommandError, CommandResult};
use crate::Runtime;

fn role(value: &str) -> CommandResult<Role> {
    Role::parse(value).ok_or_else(|| CommandError::Invalid(format!("rôle inconnu : {value} (admin, editor, operator ou viewer)")))
}

/// Argon2 coûte volontairement du temps : hors du fil des requêtes.
async fn hash(password: String) -> CommandResult<String> {
    auth::check_password(&password).map_err(CommandError::Invalid)?;
    let failed = |e: String| CommandError::Invalid(format!("mot de passe non enregistré : {e}"));
    tokio::task::spawn_blocking(move || auth::hash_password(&password)).await.map_err(|e| failed(e.to_string()))?.map_err(|e| failed(e.to_string()))
}

pub async fn user_list(state: &Runtime) -> CommandResult<Vec<User>> {
    Ok(state.db.user_list().await?)
}

pub async fn user_create(state: &Runtime, email: String, name: String, role_name: String, password: String) -> CommandResult<User> {
    let email = email.trim();
    if !email.contains('@') || email.contains(char::is_whitespace) {
        return Err(CommandError::Invalid("adresse e-mail invalide".into()));
    }
    if name.trim().is_empty() {
        return Err(CommandError::Invalid("le nom est obligatoire".into()));
    }
    if state.db.user_by_email(email).await?.is_some() {
        return Err(CommandError::Invalid(format!("un compte existe déjà pour {email}")));
    }
    let hash = hash(password).await?;
    Ok(state.db.user_create(email, &name, role(&role_name)?.as_str(), &hash).await?)
}

/// Modifie nom, rôle et état d'un compte. L'espace garde toujours au moins un administrateur actif.
pub async fn user_update(state: &Runtime, id: String, name: String, role_name: String, disabled: bool) -> CommandResult<User> {
    let new_role = role(&role_name)?;
    let current = state.db.user_get(&id).await?;
    let was_active_admin = current.role == Role::Admin.as_str() && !current.disabled;
    if was_active_admin && (new_role != Role::Admin || disabled) && state.db.user_count_role(Role::Admin.as_str()).await? <= 1 {
        return Err(CommandError::Invalid("c'est le dernier administrateur de l'espace : nommez-en un autre avant de modifier ce compte".into()));
    }
    if name.trim().is_empty() {
        return Err(CommandError::Invalid("le nom est obligatoire".into()));
    }
    Ok(state.db.user_update(&id, &name, new_role.as_str(), disabled).await?)
}

/// Donne un nouveau mot de passe à un membre et ferme ses sessions.
pub async fn user_reset_password(state: &Runtime, id: String, password: String) -> CommandResult<()> {
    let hash = hash(password).await?;
    Ok(state.db.user_set_password(&id, &hash).await?)
}

/// Le membre change son propre mot de passe ; ses autres sessions sont fermées.
pub async fn me_change_password(state: &Runtime, caller: &Caller, current: String, new: String) -> CommandResult<()> {
    let Some(id) = caller.user_id.as_deref() else { return Err(CommandError::Unavailable("aucun compte n'est associé à cette connexion".into())) };
    let stored = state.db.user_password_hash(id).await?;
    let ok = tokio::task::spawn_blocking(move || auth::verify_password(&current, &stored)).await.unwrap_or(false);
    if !ok {
        return Err(CommandError::Invalid("mot de passe actuel incorrect".into()));
    }
    let hash = hash(new).await?;
    Ok(state.db.user_set_password(id, &hash).await?)
}
