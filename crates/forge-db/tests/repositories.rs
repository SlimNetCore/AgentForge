#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::Utc;
use forge_core::models::*;
use forge_db::Db;

fn agent(name: &str) -> Agent {
    Agent {
        id: String::new(),
        name: name.into(),
        role: "Développeur Rust".into(),
        system_prompt: "Tu es un dev.".into(),
        provider: LlmProvider::Ollama,
        model: "qwen2.5-coder".into(),
        temperature: 0.2,
        max_iterations: 8,
        pos_x: 10.0,
        pos_y: 20.0,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

#[tokio::test]
async fn agent_crud_roundtrip() {
    let db = Db::open_in_memory().await.unwrap();
    let a = db.create_agent(&agent("dev")).await.unwrap();
    assert!(!a.id.is_empty());
    assert_eq!(a.provider, LlmProvider::Ollama);

    let mut edited = a.clone();
    edited.name = "dev-2".into();
    let updated = db.update_agent(&edited).await.unwrap();
    assert_eq!(updated.name, "dev-2");
    assert_eq!(db.list_agents().await.unwrap().len(), 1);

    db.delete_agent(&a.id).await.unwrap();
    assert!(db.get_agent(&a.id).await.is_err());
}

#[tokio::test]
async fn pipeline_edges_skills_and_messages() {
    let db = Db::open_in_memory().await.unwrap();
    let dev = db.create_agent(&agent("dev")).await.unwrap();
    let rev = db.create_agent(&agent("reviewer")).await.unwrap();

    let p = db
        .create_pipeline(&Pipeline {
            id: String::new(),
            name: "jira-to-mr".into(),
            description: String::new(),
            enabled: true,
            trigger: serde_json::json!({"type": "jira_poll"}),
            created_at: Utc::now(),
        })
        .await
        .unwrap();
    db.add_edge(&PipelineEdge {
        id: String::new(),
        pipeline_id: p.id.clone(),
        from_agent_id: dev.id.clone(),
        to_agent_id: rev.id.clone(),
        kind: EdgeKind::Review,
        max_iterations: 3, condition: None,
    })
    .await
    .unwrap();
    assert_eq!(db.list_edges(&p.id).await.unwrap().len(), 1);

    // Skill appris : invisible tant qu'il n'est pas approuvé.
    let skill = db
        .create_skill(&Skill {
            id: String::new(),
            name: "learned_skill_x".into(),
            description: String::new(),
            content: "# X".into(),
            origin: SkillOrigin::Learned,
            status: SkillStatus::Pending,
            agent_id: Some(dev.id.clone()),
            created_at: Utc::now(),
        })
        .await
        .unwrap();
    assert!(db.skills_for_agent(&dev.id).await.unwrap().is_empty());
    db.set_skill_status(&skill.id, SkillStatus::Approved).await.unwrap();
    assert_eq!(db.skills_for_agent(&dev.id).await.unwrap().len(), 1);

    let task = db
        .create_task(&Task {
            id: String::new(),
            pipeline_id: Some(p.id.clone()),
            agent_id: Some(dev.id.clone()),
            title: "PROJ-1".into(),
            external_ref: Some("PROJ-1".into()),
            status: TaskStatus::Pending,
            input: serde_json::json!({}),
            output: None,
            error: None,
            created_at: Utc::now(),
            finished_at: None,
        })
        .await
        .unwrap();
    db.append_message(&AgentMessage {
        id: String::new(),
        task_id: task.id.clone(),
        from_agent_id: dev.id.clone(),
        to_agent_id: rev.id.clone(),
        kind: MessageKind::Request,
        summary: "diff prêt".into(),
        content: "...".into(),
        created_at: Utc::now(),
    })
    .await
    .unwrap();
    assert_eq!(db.list_messages(&task.id).await.unwrap().len(), 1);

    db.finish_task(&task.id, TaskStatus::Succeeded, Some(&serde_json::json!({"mr": 1})), None)
        .await
        .unwrap();
    let done = db.get_task(&task.id).await.unwrap();
    assert_eq!(done.status, TaskStatus::Succeeded);
    assert!(done.finished_at.is_some());

    // Cascade : supprimer l'agent supprime ses messages.
    db.delete_agent(&dev.id).await.unwrap();
    assert!(db.list_messages(&task.id).await.unwrap().is_empty());
}
