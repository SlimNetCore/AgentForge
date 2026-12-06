//! Conversations avec l'Assistant de la plateforme : sessions propres à chaque membre, tours enregistrés par le
//! serveur (la page peut être fermée pendant que l'Assistant travaille).

use forge_core::models::{Agent, LlmProvider, Task, TaskStatus};
use forge_db::assistant::{AssistantSession, AssistantTurn};
use serde::{Deserialize, Serialize};

use crate::commands::error::{CommandError, CommandResult};
use crate::Runtime;

/// Tour d'une conversation gardée ailleurs (l'ancienne conversation du navigateur).
#[derive(Deserialize)]
pub struct ImportedTurn {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub error: bool,
}

#[derive(Serialize)]
pub struct SessionWithTurns {
    pub session: AssistantSession,
    pub turns: Vec<AssistantTurn>,
}

/// Les messages sont rendus au modèle sous forme de conversation : les 24 derniers tours qui ne sont pas des
/// erreurs, chacun coupé à 12 000 caractères.
fn history_prompt(turns: &[AssistantTurn], message: &str) -> String {
    let kept: Vec<&AssistantTurn> = turns.iter().filter(|t| !t.error).collect();
    let mut input = String::new();
    if !kept.is_empty() {
        input.push_str("# Conversation jusqu'ici\n");
        for t in kept.iter().skip(kept.len().saturating_sub(24)) {
            input.push_str(&format!("[{}]\n{}\n\n", if t.role == "user" { "Utilisateur" } else { "Assistant" }, t.content.chars().take(12_000).collect::<String>()));
        }
        input.push_str("# Nouveau message de l'utilisateur\n");
    }
    input.push_str(message.trim());
    input
}

/// Texte du tour de l'Assistant pour une tâche terminée, et s'il faut l'afficher comme une erreur.
fn task_answer(task: &Task) -> (String, bool) {
    match task.status {
        TaskStatus::Cancelled => ("Arrêté.".to_owned(), false),
        TaskStatus::Failed => (task.error.clone().filter(|e| !e.trim().is_empty()).unwrap_or_else(|| "Échec.".to_owned()), true),
        _ => {
            let outputs = task.output.as_ref().and_then(|o| o.get("outputs")).and_then(|o| o.as_object());
            let answer = outputs.and_then(|o| o.values().next()).and_then(|v| v.as_str()).unwrap_or_default();
            (if answer.trim().is_empty() { "Terminé.".to_owned() } else { answer.to_owned() }, false)
        }
    }
}

fn provider_name(provider: LlmProvider) -> String {
    serde_json::to_value(provider).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn owner_of(owner: Option<String>) -> String {
    owner.unwrap_or_default()
}

/// Une session dont le tour est « en cours » alors que sa tâche est finie (application fermée en plein tour,
/// écriture ratée…) est réparée : la réponse (ou l'interruption) est enregistrée et la session libérée. Sans cela,
/// la conversation resterait « en cours » indéfiniment.
async fn release_if_dead(state: &Runtime, mut session: AssistantSession) -> CommandResult<AssistantSession> {
    let Some(task_id) = session.running_task.clone() else { return Ok(session) };
    let task = state.db.get_task(&task_id).await.ok();
    if task.as_ref().is_some_and(|t| matches!(t.status, TaskStatus::Pending | TaskStatus::Running)) {
        return Ok(session);
    }
    let (content, error) = task.as_ref().map_or_else(|| ("Interrompu.".to_owned(), true), task_answer);
    state.db.assistant_turn_append(&session.id, "assistant", &content, Some(&task_id), error).await?;
    state.db.assistant_session_clear_running(&session.id, &task_id).await?;
    session.running_task = None;
    Ok(session)
}

pub async fn assistant_session_list(state: &Runtime, owner: Option<String>) -> CommandResult<Vec<AssistantSession>> {
    let mut sessions = Vec::new();
    for s in state.db.assistant_session_list(&owner_of(owner)).await? {
        sessions.push(release_if_dead(state, s).await?);
    }
    Ok(sessions)
}

pub async fn assistant_session_get(state: &Runtime, session_id: String, owner: Option<String>) -> CommandResult<SessionWithTurns> {
    let session = release_if_dead(state, state.db.assistant_session_get(&session_id, &owner_of(owner)).await?).await?;
    let turns = state.db.assistant_turns(&session.id).await?;
    Ok(SessionWithTurns { session, turns })
}

/// `ask`, `auto` ou `plan` ; autre chose est refusé.
fn valid_mode(mode: &str) -> CommandResult<&str> {
    match mode {
        "ask" | "auto" | "plan" => Ok(mode),
        _ => Err(CommandError::Invalid("mode inconnu (ask, auto ou plan)".into())),
    }
}

/// Sans mode demandé : `auto` (en équipe, `team_rules` impose `ask` quand rien n'est précisé).
pub async fn assistant_session_create(state: &Runtime, provider: LlmProvider, model: String, mode: Option<String>, owner: Option<String>) -> CommandResult<AssistantSession> {
    let mode = valid_mode(mode.as_deref().unwrap_or("auto"))?;
    Ok(state.db.assistant_session_create(&owner_of(owner), &provider_name(provider), model.trim(), mode).await?)
}

pub async fn assistant_session_update(state: &Runtime, session_id: String, title: Option<String>, provider: Option<LlmProvider>, model: Option<String>, mode: Option<String>, owner: Option<String>) -> CommandResult<AssistantSession> {
    let owner = owner_of(owner);
    let provider = provider.map(provider_name);
    let mode = mode.as_deref().map(valid_mode).transpose()?;
    state.db.assistant_session_update(&session_id, &owner, title.as_deref().map(str::trim), provider.as_deref(), model.as_deref().map(str::trim), mode).await?;
    Ok(state.db.assistant_session_get(&session_id, &owner).await?)
}

pub async fn assistant_session_delete(state: &Runtime, session_id: String, owner: Option<String>) -> CommandResult<()> {
    let owner = owner_of(owner);
    // Supprimer la conversation arrête l'Assistant : sinon il continuerait à modifier agents et pipelines sans
    // que plus rien ne permette de l'arrêter.
    if let Some(task) = state.db.assistant_session_get(&session_id, &owner).await?.running_task {
        state.orchestrator.cancel(&task);
    }
    Ok(state.db.assistant_session_delete(&session_id, &owner).await?)
}

pub async fn assistant_session_import(state: &Runtime, provider: LlmProvider, model: String, title: String, turns: Vec<ImportedTurn>, owner: Option<String>) -> CommandResult<AssistantSession> {
    let owner = owner_of(owner);
    let session = state.db.assistant_session_create(&owner, &provider_name(provider), model.trim(), "auto").await?;
    state.db.assistant_session_update(&session.id, &owner, Some(title.trim()), None, None, None).await?;
    for t in turns.iter().filter(|t| matches!(t.role.as_str(), "user" | "assistant")) {
        state.db.assistant_turn_append(&session.id, &t.role, &t.content, None, t.error).await?;
    }
    Ok(state.db.assistant_session_get(&session.id, &owner).await?)
}

/// Envoie un message à l'Assistant (agent virtuel, outils de la plateforme + construction de pipelines).
/// L'exécution tourne en arrière-plan ; sa réponse est enregistrée comme tour de la session par le serveur.
pub async fn assistant_send(state: &Runtime, session_id: String, message: String, owner: Option<String>) -> CommandResult<Task> {
    let session = state.db.assistant_session_get(&session_id, &owner_of(owner)).await?;
    if message.trim().is_empty() {
        return Err(CommandError::Invalid("le message est vide".into()));
    }
    if session.model.trim().is_empty() {
        return Err(CommandError::Invalid("choisissez un modèle".into()));
    }
    if let Some(running) = &session.running_task {
        match state.db.get_task(running).await {
            Ok(t) if matches!(t.status, TaskStatus::Pending | TaskStatus::Running) => return Err(CommandError::Invalid("L’Assistant travaille encore sur le message précédent.".into())),
            // Tour terminé (ou tâche disparue) : la session n'est plus occupée.
            _ => state.db.assistant_session_set_running(&session.id, None).await?,
        }
    }
    let provider: LlmProvider = serde_json::from_value(serde_json::Value::String(session.provider.clone())).map_err(|_| CommandError::Invalid("fournisseur de la session inconnu".into()))?;
    let turns = state.db.assistant_turns(&session.id).await?;
    let input = history_prompt(&turns, &message);
    state.db.assistant_turn_append(&session.id, "user", message.trim(), None, false).await?;
    if session.title.is_empty() {
        let title: String = message.trim().chars().take(60).collect();
        state.db.assistant_session_update(&session.id, &session.owner, Some(&title), None, None, None).await?;
    }
    let agent = Agent {
        version: 1,
        id: forge_orchestrator::ASSISTANT_ID.into(),
        name: forge_orchestrator::ASSISTANT_NAME.into(),
        role: "Assistant de la plateforme".into(),
        system_prompt: forge_orchestrator::ASSISTANT_PROMPT.into(),
        provider,
        model: session.model.trim().to_owned(),
        temperature: 0.2,
        max_iterations: 150,
        pos_x: 0.0,
        pos_y: 0.0,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    let task = state.orchestrator.create_agent_task(&agent, "Assistant", &input).await?;
    state.db.assistant_session_set_running(&session.id, Some(&task.id)).await?;
    let (orch, db, to_run, session_id) = (state.orchestrator.clone(), state.db.clone(), task.clone(), session.id.clone());
    tokio::spawn(async move {
        if let Err(e) = orch.execute_agent_task(&to_run, agent).await {
            tracing::error!(task = %to_run.id, error = %e, "assistant error");
        }
        // La réponse est enregistrée ici, que la page soit encore ouverte ou non.
        let (content, error) = match db.get_task(&to_run.id).await {
            Ok(t) if matches!(t.status, TaskStatus::Pending | TaskStatus::Running) => ("Échec.".to_owned(), true),
            Ok(t) => task_answer(&t),
            Err(_) => ("Échec.".to_owned(), true),
        };
        // Base momentanément occupée : on réessaie. Si tout échoue, la session sera réparée à sa prochaine lecture.
        for attempt in 1..=3 {
            match db.assistant_turn_append(&session_id, "assistant", &content, Some(&to_run.id), error).await {
                Ok(_) => break,
                Err(e) => {
                    tracing::error!(task = %to_run.id, attempt, error = %e, "assistant answer not saved");
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                }
            }
        }
        if let Err(e) = db.assistant_session_clear_running(&session_id, &to_run.id).await {
            tracing::error!(task = %to_run.id, error = %e, "assistant session not released");
        }
    });
    Ok(task)
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::commands::{dispatch, Caller, Role};
    use crate::commands::error::CommandError;
    use crate::Runtime;

    fn member(id: &str, role: Role) -> Caller {
        Caller { user_id: Some(id.into()), name: id.into(), role, team: true, client: None }
    }

    fn turn(role: &str, content: &str, error: bool) -> forge_db::assistant::AssistantTurn {
        forge_db::assistant::AssistantTurn { id: String::new(), session_id: String::new(), seq: 0, role: role.into(), content: content.into(), task_id: None, error, undone: false, created_at: chrono::Utc::now() }
    }

    #[test]
    fn history_prompt_keeps_the_last_24_ok_turns_and_clips_long_ones() {
        assert_eq!(history_prompt(&[], " bonjour "), "bonjour");
        let mut turns: Vec<_> = (0..30).map(|i| turn(if i % 2 == 0 { "user" } else { "assistant" }, &format!("tour {i}"), false)).collect();
        turns.push(turn("assistant", "ERREUR-A-IGNORER", true));
        turns.push(turn("user", &"x".repeat(20_000), false));
        let p = history_prompt(&turns, "suite");
        assert!(p.starts_with("# Conversation jusqu'ici\n"));
        assert!(p.ends_with("# Nouveau message de l'utilisateur\nsuite"));
        assert!(!p.contains("ERREUR-A-IGNORER"));
        assert!(!p.contains("tour 6\n") && p.contains("tour 7\n"), "seuls les 24 derniers tours valides restent");
        assert!(!p.contains(&"x".repeat(12_001)) && p.contains(&"x".repeat(12_000)));
    }

    #[test]
    fn task_answer_reads_the_first_output_and_reports_failures() {
        use forge_core::models::{Task, TaskStatus};
        let task = |status, output: Option<Value>, error: Option<&str>| Task { id: "t".into(), pipeline_id: None, agent_id: None, title: String::new(), external_ref: None, status, input: json!({}), output, error: error.map(str::to_owned), created_at: chrono::Utc::now(), finished_at: None };
        assert_eq!(task_answer(&task(TaskStatus::Succeeded, Some(json!({ "outputs": { "A": "réponse" } })), None)), ("réponse".to_owned(), false));
        assert_eq!(task_answer(&task(TaskStatus::Succeeded, None, None)), ("Terminé.".to_owned(), false));
        assert_eq!(task_answer(&task(TaskStatus::Failed, None, Some("modèle introuvable"))), ("modèle introuvable".to_owned(), true));
        assert_eq!(task_answer(&task(TaskStatus::Cancelled, None, Some("Exécution arrêtée par l'utilisateur."))), ("Arrêté.".to_owned(), false));
    }

    async fn session_of(rt: &Runtime, who: &Caller) -> anyhow::Result<String> {
        let created = dispatch(rt, who, "assistant_session_create", json!({ "provider": "gemini", "model": "m" }), None).await?;
        Ok(created["id"].as_str().unwrap_or_default().to_owned())
    }

    #[tokio::test]
    async fn a_member_cannot_read_or_change_another_members_session() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let (sara, amine) = (member("sara", Role::Editor), member("amine", Role::Editor));
        let id = session_of(&rt, &sara).await?;
        assert_eq!(dispatch(&rt, &amine, "assistant_session_list", Value::Null, None).await?, json!([]));
        // Même en forgeant le propriétaire, le serveur impose le sien.
        for cmd in ["assistant_session_get", "assistant_session_delete"] {
            let r = dispatch(&rt, &amine, cmd, json!({ "sessionId": id, "owner": "sara" }), None).await;
            assert!(matches!(r, Err(CommandError::Db(forge_db::DbError::NotFound { .. }))), "{cmd}: {r:?}");
        }
        let r = dispatch(&rt, &amine, "assistant_session_update", json!({ "sessionId": id, "title": "pris", "owner": "sara" }), None).await;
        assert!(matches!(r, Err(CommandError::Db(forge_db::DbError::NotFound { .. }))), "{r:?}");
        let r = dispatch(&rt, &amine, "assistant_send", json!({ "sessionId": id, "message": "salut", "owner": "sara" }), None).await;
        assert!(matches!(r, Err(CommandError::Db(forge_db::DbError::NotFound { .. }))), "{r:?}");
        let mine = dispatch(&rt, &sara, "assistant_session_get", json!({ "sessionId": id }), None).await?;
        assert_eq!(mine["session"]["title"], "");
        assert_eq!(mine["turns"], json!([]));
        Ok(())
    }

    #[tokio::test]
    async fn the_answer_is_saved_even_when_nobody_waits() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let sara = member("sara", Role::Editor);
        let id = session_of(&rt, &sara).await?;
        let task = dispatch(&rt, &sara, "assistant_send", json!({ "sessionId": id, "message": "Bonjour à toi" }), None).await?;
        let task_id = task["id"].as_str().unwrap_or_default().to_owned();
        // Personne n'attend : on relit la session jusqu'à voir la réponse (échec attendu : aucun modèle « m »).
        let mut got = Value::Null;
        for _ in 0..100 {
            got = dispatch(&rt, &sara, "assistant_session_get", json!({ "sessionId": id }), None).await?;
            if got["turns"].as_array().is_some_and(|t| t.len() == 2) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(got["turns"].as_array().map(Vec::len), Some(2), "{got}");
        assert_eq!((got["turns"][0]["role"].as_str(), got["turns"][0]["content"].as_str()), (Some("user"), Some("Bonjour à toi")));
        assert_eq!((got["turns"][1]["role"].as_str(), got["turns"][1]["task_id"].as_str(), got["turns"][1]["error"].as_bool()), (Some("assistant"), Some(task_id.as_str()), Some(true)));
        assert_eq!(got["session"]["title"], "Bonjour à toi");
        assert_eq!(got["session"]["running_task"], Value::Null);
        Ok(())
    }

    #[tokio::test]
    async fn a_second_send_while_running_is_refused() -> anyhow::Result<()> {
        use forge_core::models::TaskStatus;
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let sara = member("sara", Role::Editor);
        let id = session_of(&rt, &sara).await?;
        // Un tour en cours : une tâche créée à la main et restée « en attente ».
        let busy = rt.db.create_task(&forge_core::models::Task { id: String::new(), pipeline_id: None, agent_id: None, title: "Assistant".into(), external_ref: None, status: TaskStatus::Pending, input: json!({ "input": "x" }), output: None, error: None, created_at: chrono::Utc::now(), finished_at: None }).await?;
        rt.db.assistant_session_set_running(&id, Some(&busy.id)).await?;
        let r = dispatch(&rt, &sara, "assistant_send", json!({ "sessionId": id, "message": "encore" }), None).await;
        assert!(matches!(&r, Err(CommandError::Invalid(m)) if m.contains("travaille encore")), "{r:?}");
        assert_eq!(rt.db.assistant_turns(&id).await?.len(), 0, "le message refusé n'est pas enregistré");
        // La tâche se termine : plus rien ne bloque.
        rt.db.finish_task(&busy.id, TaskStatus::Succeeded, None, None).await?;
        assert!(dispatch(&rt, &sara, "assistant_send", json!({ "sessionId": id, "message": "encore" }), None).await.is_ok());
        Ok(())
    }

    #[tokio::test]
    async fn import_creates_one_session_with_its_turns() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let local = Caller::local();
        let turns = json!([{ "role": "user", "content": "Salut" }, { "role": "assistant", "content": "Bonjour", "error": false }, { "role": "assistant", "content": "Échec", "error": true }]);
        let s = dispatch(&rt, &local, "assistant_session_import", json!({ "provider": "gemini", "model": "g", "title": "Ancienne conversation", "turns": turns }), None).await?;
        let got = dispatch(&rt, &local, "assistant_session_get", json!({ "sessionId": s["id"] }), None).await?;
        assert_eq!(got["session"]["title"], "Ancienne conversation");
        assert_eq!(got["turns"].as_array().map(Vec::len), Some(3));
        assert_eq!(got["turns"][2]["error"], true);
        let list = dispatch(&rt, &local, "assistant_session_list", Value::Null, None).await?;
        assert_eq!(list.as_array().map(Vec::len), Some(1));
        Ok(())
    }

    #[tokio::test]
    async fn a_session_stuck_on_a_dead_task_is_released_with_an_error_turn() -> anyhow::Result<()> {
        use forge_core::models::TaskStatus;
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let sara = member("sara", Role::Editor);
        let id = session_of(&rt, &sara).await?;
        // L'application s'est arrêtée en plein tour : la tâche a été marquée en échec au redémarrage.
        let dead = rt.db.create_task(&forge_core::models::Task { id: String::new(), pipeline_id: None, agent_id: None, title: "Assistant".into(), external_ref: None, status: TaskStatus::Pending, input: json!({ "input": "x" }), output: None, error: None, created_at: chrono::Utc::now(), finished_at: None }).await?;
        rt.db.finish_task(&dead.id, TaskStatus::Failed, None, Some("Interrompue par l'arrêt de l'application.")).await?;
        rt.db.assistant_session_set_running(&id, Some(&dead.id)).await?;
        let list = dispatch(&rt, &sara, "assistant_session_list", Value::Null, None).await?;
        assert_eq!(list[0]["running_task"], Value::Null, "la liste ne montre plus « en cours »");
        let got = dispatch(&rt, &sara, "assistant_session_get", json!({ "sessionId": id }), None).await?;
        assert_eq!(got["session"]["running_task"], Value::Null);
        assert_eq!(got["turns"].as_array().map(Vec::len), Some(1));
        assert_eq!((got["turns"][0]["role"].as_str(), got["turns"][0]["error"].as_bool(), got["turns"][0]["content"].as_str()), (Some("assistant"), Some(true), Some("Interrompue par l'arrêt de l'application.")));
        // Relire ne duplique rien.
        let again = dispatch(&rt, &sara, "assistant_session_get", json!({ "sessionId": id }), None).await?;
        assert_eq!(again["turns"].as_array().map(Vec::len), Some(1));
        Ok(())
    }

    #[tokio::test]
    async fn assistant_writes_are_not_announced_to_everyone() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let mut events = rt.bus.subscribe();
        let sara = member("sara", Role::Editor);
        let id = session_of(&rt, &sara).await?;
        dispatch(&rt, &sara, "assistant_session_update", json!({ "sessionId": id, "title": "Mon titre" }), None).await?;
        // Le titre ou l'identifiant d'une conversation ne regarde pas les collègues.
        while let Ok(e) = events.try_recv() {
            assert!(!matches!(e, forge_orchestrator::events::BusEvent::Changed { .. }), "{e:?}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_viewer_reads_sessions_but_cannot_send() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::init(dir.path()).await?;
        let viewer = member("v", Role::Viewer);
        assert!(dispatch(&rt, &viewer, "assistant_session_list", Value::Null, None).await.is_ok());
        let r = dispatch(&rt, &viewer, "assistant_send", json!({ "sessionId": "x", "message": "m" }), None).await;
        assert!(matches!(r, Err(CommandError::Forbidden(_))));
        Ok(())
    }
}
