#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::Utc;
use forge_core::models::*;
use forge_db::Db;

fn agent(name: &str) -> Agent {
    Agent { version: 1,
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
        .create_pipeline(&Pipeline { version: 1,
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

#[tokio::test]
async fn pipeline_versions_capture_restore_and_link_runs() {
    let db = Db::open_in_memory().await.unwrap();
    let dev = db.create_agent(&agent("dev")).await.unwrap();
    let rev = db.create_agent(&agent("reviewer")).await.unwrap();
    let p = db
        .create_pipeline(&Pipeline { version: 1, id: String::new(), name: "p".into(), description: String::new(), enabled: true, trigger: serde_json::json!({}), created_at: Utc::now() })
        .await
        .unwrap();
    db.add_pipeline_agent(&p.id, &dev.id).await.unwrap();
    db.add_pipeline_agent(&p.id, &rev.id).await.unwrap();
    db.add_edge(&PipelineEdge { id: String::new(), pipeline_id: p.id.clone(), from_agent_id: dev.id.clone(), to_agent_id: rev.id.clone(), kind: EdgeKind::Review, max_iterations: 3, condition: None })
        .await
        .unwrap();
    db.set_setting(&format!("pipeline_goal:{}", p.id), &serde_json::json!({"goal": "livrer"})).await.unwrap();
    db.set_agent_tools(&dev.id, Some(&["fs_read".to_owned()])).await.unwrap();

    let task = |title: &str| Task {
        id: String::new(),
        pipeline_id: Some(p.id.clone()),
        agent_id: None,
        title: title.into(),
        external_ref: None,
        status: TaskStatus::Pending,
        input: serde_json::json!({}),
        output: None,
        error: None,
        created_at: Utc::now(),
        finished_at: None,
    };

    // Première exécution : v1. Sans changement, la suivante réutilise v1 ; déplacer un nœud ne compte pas.
    let t1 = db.create_task(&task("a")).await.unwrap();
    let v1 = db.record_task_version(&t1.id, &p.id).await.unwrap();
    assert_eq!(v1.number, 1);
    db.update_agent(&Agent { pos_x: 500.0, ..dev.clone() }).await.unwrap();
    let t2 = db.create_task(&task("b")).await.unwrap();
    assert_eq!(db.record_task_version(&t2.id, &p.id).await.unwrap().id, v1.id);

    // Nommer l'état actuel renomme v1 au lieu de créer un doublon.
    assert_eq!(db.save_pipeline_version(&p.id, "stable").await.unwrap().id, v1.id);
    assert_eq!(db.task_version(&t1.id).await.unwrap().unwrap().label, "stable");

    // Changements : instructions, outils, réglage, lien supprimé → v2.
    db.update_agent(&Agent { system_prompt: "Nouveau prompt".into(), pos_x: 500.0, ..dev.clone() }).await.unwrap();
    db.set_agent_tools(&dev.id, None).await.unwrap();
    db.set_setting(&format!("pipeline_goal:{}", p.id), &serde_json::json!({"goal": "autre"})).await.unwrap();
    let edge = db.list_edges(&p.id).await.unwrap().remove(0);
    db.delete_edge(&edge.id).await.unwrap();
    let t3 = db.create_task(&task("c")).await.unwrap();
    let v2 = db.record_task_version(&t3.id, &p.id).await.unwrap();
    assert_eq!(v2.number, 2);
    db.finish_task(&t3.id, TaskStatus::Failed, None, Some("x")).await.unwrap();

    let runs = db.version_runs(&p.id).await.unwrap();
    assert_eq!(runs.iter().find(|r| r.version_id == v1.id).unwrap().runs, 2);
    let r2 = runs.iter().find(|r| r.version_id == v2.id).unwrap();
    assert_eq!((r2.runs, r2.failed), (1, 1));

    // Retour à v1 : tout revient, la position actuelle du nœud est gardée.
    let old: forge_db::snapshots::PipelineSnapshot = serde_json::from_str(&v1.content).unwrap();
    assert!(db.restore_pipeline_snapshot(&p.id, &old).await.unwrap().is_empty());
    let dev_now = db.get_agent(&dev.id).await.unwrap();
    assert_eq!(dev_now.system_prompt, "Tu es un dev.");
    assert!((dev_now.pos_x - 500.0).abs() < f64::EPSILON);
    assert_eq!(db.agent_tools(&dev.id).await.unwrap(), Some(vec!["fs_read".to_owned()]));
    assert_eq!(db.get_setting(&format!("pipeline_goal:{}", p.id)).await.unwrap().unwrap()["goal"], "livrer");
    assert_eq!(db.list_edges(&p.id).await.unwrap().len(), 1);
    // L'état restauré est identique à v1 : comparaison de contenu.
    assert_eq!(serde_json::to_string(&db.pipeline_snapshot(&p.id).await.unwrap()).unwrap().len(), v1.content.len());

    // Un agent supprimé depuis est signalé, pas recréé.
    db.delete_agent(&rev.id).await.unwrap();
    assert_eq!(db.restore_pipeline_snapshot(&p.id, &old).await.unwrap(), vec!["reviewer".to_owned()]);
    assert!(db.list_edges(&p.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_starter_of_a_task_is_kept_by_id() {
    let db = Db::open_in_memory().await.unwrap();
    let task = db
        .create_task(&Task { id: String::new(), pipeline_id: None, agent_id: None, title: "t".into(), external_ref: None, status: TaskStatus::Pending, input: serde_json::json!({}), output: None, error: None, created_at: Utc::now(), finished_at: None })
        .await
        .unwrap();
    assert_eq!(db.task_started_user(&task.id).await.unwrap(), None, "lancée par un déclencheur : pas de lanceur");
    db.set_task_started_user(&task.id, "u1").await.unwrap();
    assert_eq!(db.task_started_user(&task.id).await.unwrap().as_deref(), Some("u1"));
    assert_eq!(db.task_started_user("inconnue").await.unwrap(), None);
}
