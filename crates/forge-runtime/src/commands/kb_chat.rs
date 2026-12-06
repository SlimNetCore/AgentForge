//! Conversations du chat de connaissance : à leur propriétaire, partageables en lecture, copiables à son compte.

use forge_db::kb_conversations::KbConversation;
use serde::Serialize;
use serde_json::{json, Value};

use crate::commands::error::{CommandError, CommandResult};
use crate::Runtime;

/// Taille maximale du contenu d'une conversation enregistrée.
pub const MAX_BYTES: usize = 2_000_000;

fn owner_of(owner: Option<String>) -> String {
    owner.unwrap_or_default()
}

#[derive(Serialize)]
pub struct SharedConversation {
    pub conversation: KbConversation,
    pub owner_name: String,
}

/// Les conversations de l'appelant avec cet agent (sans leur contenu).
pub async fn kb_conv_list(state: &Runtime, agent_id: String, owner: Option<String>) -> CommandResult<Vec<KbConversation>> {
    Ok(state.db.kb_conv_list(&owner_of(owner), &agent_id).await?)
}

pub async fn kb_conv_get(state: &Runtime, id: String, owner: Option<String>) -> CommandResult<KbConversation> {
    Ok(state.db.kb_conv_get(&id, &owner_of(owner)).await?)
}

/// Crée ou met à jour la conversation de l'appelant ; `data` ne dépasse pas 2 Mo.
pub async fn kb_conv_save(state: &Runtime, agent_id: String, id: Option<String>, title: String, data: Value, owner: Option<String>) -> CommandResult<KbConversation> {
    let data = serde_json::to_string(&data).map_err(|e| CommandError::Invalid(e.to_string()))?;
    if data.len() > MAX_BYTES {
        return Err(CommandError::Invalid("la conversation est trop volumineuse pour être enregistrée (2 Mo au plus) : commencez-en une nouvelle".into()));
    }
    let title: String = title.trim().chars().take(120).collect();
    Ok(state.db.kb_conv_save(&owner_of(owner), &agent_id, id.as_deref(), &title, &data).await?)
}

pub async fn kb_conv_delete(state: &Runtime, id: String, owner: Option<String>) -> CommandResult<()> {
    Ok(state.db.kb_conv_delete(&id, &owner_of(owner)).await?)
}

/// Partage (ou arrête de partager) une conversation en lecture avec l'équipe : réservé à son propriétaire.
pub async fn kb_conv_share(state: &Runtime, id: String, shared: bool, owner: Option<String>) -> CommandResult<KbConversation> {
    let owner = owner_of(owner);
    state.db.kb_conv_set_shared(&id, &owner, shared).await?;
    Ok(state.db.kb_conv_get(&id, &owner).await?)
}

/// Conversations partagées par d'autres membres avec cet agent (`owner` est ici le lecteur).
pub async fn kb_conv_shared_list(state: &Runtime, agent_id: String, owner: Option<String>) -> CommandResult<Vec<SharedConversation>> {
    Ok(state.db.kb_conv_shared_list(&owner_of(owner), &agent_id).await?.into_iter().map(|(conversation, owner_name)| SharedConversation { conversation, owner_name }).collect())
}

/// Lecture d'une conversation partagée par un autre membre. N'écrit rien.
pub async fn kb_conv_shared_get(state: &Runtime, id: String, owner: Option<String>) -> CommandResult<SharedConversation> {
    let (conversation, owner_name) = state.db.kb_conv_get_shared(&id, &owner_of(owner)).await?;
    Ok(SharedConversation { conversation, owner_name })
}

/// Reprend une conversation partagée à son compte : même agent, titre « Copie de … », non partagée.
pub async fn kb_conv_fork(state: &Runtime, id: String, owner: Option<String>) -> CommandResult<KbConversation> {
    let viewer = owner_of(owner);
    let (source, _) = state.db.kb_conv_get_shared(&id, &viewer).await?;
    let title = format!("Copie de {}", if source.title.is_empty() { "conversation" } else { source.title.as_str() });
    Ok(state.db.kb_conv_save(&viewer, &source.agent_id, None, &title, &source.data).await?)
}

/// Application locale seulement : reprend l'ancien historique (`chat_history:<agent>`) dans les conversations, une
/// fois. Sur un espace d'équipe (des membres existent) il reste en place : on ne sait pas à qui il appartient.
pub async fn kb_conv_import_legacy(state: &Runtime, agent_id: String, owner: Option<String>) -> CommandResult<i64> {
    if !owner_of(owner.clone()).is_empty() || state.db.user_count().await? > 0 {
        return Ok(0);
    }
    let key = format!("chat_history:{agent_id}");
    let Some(old) = state.db.get_setting(&key).await? else { return Ok(0) };
    let items = old.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    // La clé est vidée AVANT l'insertion : deux appels simultanés ne reprennent pas deux fois les mêmes conversations.
    state.db.set_setting(&key, &json!({ "items": [] })).await?;
    let mut imported = 0;
    // Du plus ancien au plus récent : l'ordre d'origine se retrouve à la lecture.
    for conv in items.iter().rev() {
        let title = conv.get("title").and_then(Value::as_str).unwrap_or_default();
        let msgs = conv.get("msgs").cloned().unwrap_or_else(|| json!([]));
        // Une conversation refusée (trop volumineuse) est ignorée : elle ne bloque pas les autres.
        match kb_conv_save(state, agent_id.clone(), None, title.to_owned(), json!({ "msgs": msgs }), None).await {
            Ok(_) => imported += 1,
            Err(e) => tracing::warn!(error = %e, title, "legacy conversation skipped"),
        }
    }
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use crate::commands::{dispatch, Caller, Role};
    use crate::commands::error::CommandError;
    use crate::Runtime;

    fn member(id: &str, role: Role) -> Caller {
        Caller { user_id: Some(id.into()), name: id.into(), role, team: true, client: None }
    }

    fn not_found<T: std::fmt::Debug>(r: &Result<T, CommandError>) -> bool {
        matches!(r, Err(CommandError::Db(forge_db::DbError::NotFound { .. })))
    }

    async fn save(rt: &Runtime, who: &Caller, title: &str) -> anyhow::Result<String> {
        let c = dispatch(rt, who, "kb_conv_save", json!({ "agentId": "a1", "title": title, "data": { "msgs": [{ "role": "user", "content": "q" }] } }), None).await?;
        Ok(c["id"].as_str().unwrap_or_default().to_owned())
    }

    #[tokio::test]
    async fn a_member_cannot_read_change_or_delete_another_members_conversation() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let (sara, amine) = (member("sara", Role::Editor), member("amine", Role::Editor));
        let id = save(&rt, &sara, "Privée").await?;
        for (cmd, args) in [
            ("kb_conv_get", json!({ "id": id })),
            ("kb_conv_save", json!({ "agentId": "a1", "id": id, "title": "pris", "data": {} })),
            ("kb_conv_delete", json!({ "id": id })),
            ("kb_conv_share", json!({ "id": id, "shared": true })),
            ("kb_conv_shared_get", json!({ "id": id })),
            ("kb_conv_fork", json!({ "id": id })),
        ] {
            let r = dispatch(&rt, &amine, cmd, args, None).await;
            assert!(not_found(&r), "{cmd} : {r:?}");
        }
        assert_eq!(dispatch(&rt, &amine, "kb_conv_list", json!({ "agentId": "a1" }), None).await?.as_array().map(Vec::len), Some(0));
        assert_eq!(dispatch(&rt, &sara, "kb_conv_get", json!({ "id": id }), None).await?["title"], "Privée");
        Ok(())
    }

    #[tokio::test]
    async fn the_conversation_commands_force_the_caller_as_owner() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let (sara, amine) = (member("sara", Role::Editor), member("amine", Role::Editor));
        let id = save(&rt, &sara, "Privée").await?;
        // Amine se fait passer pour Sara dans les arguments : sans effet.
        let r = dispatch(&rt, &amine, "kb_conv_get", json!({ "id": id, "owner": "sara" }), None).await;
        assert!(not_found(&r), "{r:?}");
        let saved = dispatch(&rt, &amine, "kb_conv_save", json!({ "agentId": "a1", "title": "à moi", "data": {}, "owner": "sara" }), None).await?;
        assert_eq!(saved["owner"], "amine", "la conversation est créée au nom de l'appelant");
        Ok(())
    }

    #[tokio::test]
    async fn a_shared_conversation_is_readable_and_copyable_but_not_changeable() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let (sara, amine) = (member("sara", Role::Editor), member("amine", Role::Viewer));
        let id = save(&rt, &sara, "Revue").await?;
        dispatch(&rt, &sara, "kb_conv_share", json!({ "id": id, "shared": true }), None).await?;
        let list = dispatch(&rt, &amine, "kb_conv_shared_list", json!({ "agentId": "a1" }), None).await?;
        assert_eq!(list.as_array().map(Vec::len), Some(1));
        let got = dispatch(&rt, &amine, "kb_conv_shared_get", json!({ "id": id }), None).await?;
        assert_eq!(got["conversation"]["title"], "Revue");
        for (cmd, args) in [("kb_conv_save", json!({ "agentId": "a1", "id": id, "title": "x", "data": {} })), ("kb_conv_delete", json!({ "id": id })), ("kb_conv_share", json!({ "id": id, "shared": false })), ("kb_conv_get", json!({ "id": id }))] {
            let r = dispatch(&rt, &amine, cmd, args, None).await;
            assert!(not_found(&r) || matches!(r, Err(CommandError::Forbidden(_))), "{cmd} : {r:?}");
        }
        // Un lecteur (rôle) ne peut pas copier : la copie est une écriture.
        assert!(matches!(dispatch(&rt, &amine, "kb_conv_fork", json!({ "id": id }), None).await, Err(CommandError::Forbidden(_))));
        let bob = member("bob", Role::Editor);
        let copy = dispatch(&rt, &bob, "kb_conv_fork", json!({ "id": id }), None).await?;
        assert_eq!((copy["owner"].as_str(), copy["shared"].as_bool(), copy["title"].as_str()), (Some("bob"), Some(false), Some("Copie de Revue")));
        assert_eq!(copy["data"], got["conversation"]["data"], "le contenu est copié");
        Ok(())
    }

    #[tokio::test]
    async fn an_oversized_conversation_is_refused() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let sara = member("sara", Role::Editor);
        let big = "x".repeat(super::MAX_BYTES + 1);
        let r = dispatch(&rt, &sara, "kb_conv_save", json!({ "agentId": "a1", "title": "t", "data": { "msgs": big } }), None).await;
        assert!(matches!(r, Err(CommandError::Invalid(_))), "{r:?}");
        Ok(())
    }

    #[tokio::test]
    async fn an_operator_can_keep_and_share_their_own_conversations() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let op = member("op", Role::Operator);
        let id = save(&rt, &op, "Ma question").await?;
        dispatch(&rt, &op, "kb_conv_share", json!({ "id": id, "shared": true }), None).await?;
        dispatch(&rt, &op, "kb_conv_delete", json!({ "id": id }), None).await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_legacy_conversation_over_the_limit_is_skipped_and_the_old_key_is_emptied_first() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let big = "x".repeat(2_100_000);
        rt.db.set_setting("chat_history:a1", &json!({ "items": [
            { "id": "1", "title": "ok", "updated": 1, "msgs": [{ "role": "user", "content": "q" }] },
            { "id": "2", "title": "trop gros", "updated": 2, "msgs": [{ "role": "user", "content": big }] },
        ] })).await?;
        let local = Caller::local();
        assert_eq!(dispatch(&rt, &local, "kb_conv_import_legacy", json!({ "agentId": "a1" }), None).await?, 1, "la trop grosse est ignorée, l'autre reprise");
        assert_eq!(dispatch(&rt, &local, "kb_conv_import_legacy", json!({ "agentId": "a1" }), None).await?, 0, "pas de ré-import en double");
        let list = dispatch(&rt, &local, "kb_conv_list", json!({ "agentId": "a1" }), None).await?;
        assert_eq!(list.as_array().map(Vec::len), Some(1));
        Ok(())
    }

    #[tokio::test]
    async fn the_legacy_history_is_imported_once_in_local_mode() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let local = Caller { user_id: None, name: "local".into(), role: Role::Admin, team: false, client: None };
        rt.db.set_setting("chat_history:a1", &json!({ "items": [{ "id": "n", "title": "Récente", "updated": 2, "msgs": [{ "role": "user", "content": "q2" }] }, { "id": "o", "title": "Ancienne", "updated": 1, "msgs": [] }] })).await?;
        let n: Value = dispatch(&rt, &local, "kb_conv_import_legacy", json!({ "agentId": "a1" }), None).await?;
        assert_eq!(n, 2);
        let list = dispatch(&rt, &local, "kb_conv_list", json!({ "agentId": "a1" }), None).await?;
        let titles: Vec<&str> = list.as_array().map(|a| a.iter().filter_map(|c| c["title"].as_str()).collect()).unwrap_or_default();
        assert_eq!(titles, ["Récente", "Ancienne"], "l'ordre d'origine est conservé");
        assert_eq!(dispatch(&rt, &local, "kb_conv_import_legacy", json!({ "agentId": "a1" }), None).await?, 0, "une seule fois");
        assert_eq!(dispatch(&rt, &local, "kb_conv_list", json!({ "agentId": "a1" }), None).await?.as_array().map(Vec::len), Some(2));
        Ok(())
    }

    #[tokio::test]
    async fn the_legacy_history_is_left_alone_in_team_mode() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        rt.db.user_create("sara@x.fr", "Sara", "admin", "h").await?;
        rt.db.set_setting("chat_history:a1", &json!({ "items": [{ "id": "n", "title": "Partagée", "updated": 1, "msgs": [] }] })).await?;
        let sara = member("sara", Role::Admin);
        assert_eq!(dispatch(&rt, &sara, "kb_conv_import_legacy", json!({ "agentId": "a1" }), None).await?, 0);
        let api_key = Caller { user_id: None, name: "clé".into(), role: Role::Admin, team: true, client: None };
        assert_eq!(dispatch(&rt, &api_key, "kb_conv_import_legacy", json!({ "agentId": "a1" }), None).await?, 0, "même sans propriétaire, des membres existent");
        assert!(rt.db.get_setting("chat_history:a1").await?.is_some_and(|v| v["items"].as_array().is_some_and(|a| a.len() == 1)));
        Ok(())
    }
}
