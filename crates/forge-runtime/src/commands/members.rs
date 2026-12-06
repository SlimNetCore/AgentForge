//! Invitations par lien et groupes de membres (administrateurs seulement).

use chrono::{Duration, Utc};
use forge_db::access::Invitation;
use serde_json::{json, Value};

use crate::auth;
use crate::commands::caller::Role;
use crate::commands::error::{CommandError, CommandResult};
use crate::Runtime;

/// Validité par défaut d'une invitation, et bornes : une heure à trente jours.
const DEFAULT_HOURS: i64 = 7 * 24;
const MAX_HOURS: i64 = 30 * 24;

/// Crée une invitation. Le jeton n'est rendu qu'ici, une seule fois : la base n'en garde que l'empreinte.
/// Le rôle `admin` ne s'offre pas par lien : un administrateur se nomme depuis la liste des membres.
pub async fn invitation_create(state: &Runtime, role: String, hours: Option<i64>) -> CommandResult<Value> {
    let parsed = Role::parse(&role).ok_or_else(|| CommandError::Invalid(format!("rôle inconnu : {role} (editor, operator ou viewer)")))?;
    if parsed == Role::Admin {
        return Err(CommandError::Invalid("une invitation ne donne jamais le rôle d'administrateur : nommez-le depuis la liste des membres".into()));
    }
    let hours = hours.unwrap_or(DEFAULT_HOURS);
    if !(1..=MAX_HOURS).contains(&hours) {
        return Err(CommandError::Invalid("la validité d'une invitation va d'une heure à 30 jours".into()));
    }
    let (token, hash) = auth::new_token();
    let invitation = state.db.invitation_create(parsed.as_str(), None, Utc::now() + Duration::hours(hours), &hash).await?;
    Ok(json!({ "id": invitation.id, "token": token, "role": invitation.role, "expires_at": invitation.expires_at }))
}

pub async fn invitation_list(state: &Runtime) -> CommandResult<Vec<Invitation>> {
    Ok(state.db.invitation_list().await?)
}

pub async fn invitation_revoke(state: &Runtime, id: String) -> CommandResult<()> {
    Ok(state.db.invitation_revoke(&id).await?)
}

fn group_name(name: &str) -> CommandResult<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err(CommandError::Invalid("le nom d'un groupe compte de 1 à 60 caractères".into()));
    }
    Ok(name)
}

pub async fn group_create(state: &Runtime, name: String) -> CommandResult<Value> {
    let name = group_name(&name)?;
    let taken = state.db.group_list().await?.iter().any(|(g, _)| g.name.to_lowercase() == name.to_lowercase());
    if taken {
        return Err(CommandError::Invalid(format!("un groupe « {name} » existe déjà")));
    }
    let group = state.db.group_create(name).await?;
    Ok(json!({ "id": group.id, "name": group.name, "members": [] }))
}

pub async fn group_list(state: &Runtime) -> CommandResult<Vec<Value>> {
    Ok(state.db.group_list().await?.into_iter().map(|(g, members)| json!({ "id": g.id, "name": g.name, "members": members })).collect())
}

pub async fn group_delete(state: &Runtime, id: String) -> CommandResult<()> {
    // Un pipeline sans aucun accès listé est ouvert à tous : supprimer son seul groupe l'ouvrirait en silence.
    let mut only = Vec::new();
    for pipeline in state.db.restricted_pipelines().await? {
        let subjects = state.db.pipeline_access_get(&pipeline).await?;
        if subjects.len() == 1 && subjects[0] == forge_db::access::Subject::Group(id.clone()) {
            only.push(state.db.get_pipeline(&pipeline).await.map_or(pipeline, |p| p.name));
        }
    }
    if !only.is_empty() {
        return Err(CommandError::Invalid(format!("ce groupe est le seul accès de : {}. Ajoutez un autre membre ou groupe, ou ouvrez ces pipelines à tous, avant de le supprimer", only.join(", "))));
    }
    Ok(state.db.group_delete(&id).await?)
}

/// Remplace les membres du groupe ; un identifiant qui n'est pas un compte est refusé.
pub async fn group_set_members(state: &Runtime, id: String, user_ids: Vec<String>) -> CommandResult<()> {
    for user in &user_ids {
        state.db.user_get(user).await.map_err(|_| CommandError::Invalid("un des membres choisis n'existe pas".into()))?;
    }
    Ok(state.db.group_set_members(&id, &user_ids).await?)
}
