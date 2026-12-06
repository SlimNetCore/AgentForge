#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Scénario : un agent lit un ticket Jira, crée une branche Git, modifie un fichier,
//! pousse, ouvre une MR GitLab et commente le ticket. Jira/GitLab sont simulés ;
//! « origin » est un dépôt bare local.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_connectors::git::LocalGit;
use forge_connectors::gitlab::GitLabClient;
use forge_connectors::jira::JiraClient;
use forge_connectors::tools::ToolKit;
use forge_connectors::workspace::Workspace;
use forge_core::llm::{ChatRequest, ChatResponse, LlmClient, ToolCall};
use forge_core::runtime::{AgentConfig, AgentEvent, AgentRunner, ToolRegistry};
use forge_core::CoreResult;
use serde_json::json;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Scripted(Mutex<Vec<ChatResponse>>);
#[async_trait]
impl LlmClient for Scripted {
    async fn chat(&self, _: ChatRequest) -> CoreResult<ChatResponse> {
        let mut q = self.0.lock().unwrap();
        Ok(q.remove(0))
    }
}

fn call(name: &str, args: serde_json::Value) -> ToolCall {
    ToolCall { id: format!("id-{name}"), name: name.into(), arguments: args }
}

#[tokio::test]
async fn jira_ticket_to_gitlab_merge_request() {
    let tmp = tempfile::tempdir().unwrap();

    // origin bare + workspace avec un commit initial
    let origin = tmp.path().join("origin.git");
    git2::Repository::init_bare(&origin).unwrap();
    let ws = Workspace::create(tmp.path().join("work")).await.unwrap();
    let git = LocalGit::init(ws.root()).await.unwrap();
    git.add_remote("origin", origin.to_str().unwrap()).await.unwrap();
    ws.write_file("README.md", "# demo\n").await.unwrap();
    git.commit_all("init", "bot", "bot@example.com").await.unwrap();
    let main_branch = git.current_branch().await.unwrap();

    // Jira simulé
    let jira = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rest/api/2/issue/PROJ-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "key": "PROJ-123",
            "fields": {"summary": "Mettre à jour le README", "description": "Ajouter un titre",
                       "status": {"name": "To Do"}, "issuetype": {"name": "Task"}}
        })))
        .expect(1)
        .mount(&jira)
        .await;
    Mock::given(method("POST"))
        .and(path("/rest/api/2/issue/PROJ-123/comment"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": "1"})))
        .expect(1)
        .mount(&jira)
        .await;

    // GitLab simulé
    let gitlab = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path_regex(r"^/api/v4/projects/.+/merge_requests$"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"iid": 7, "web_url": "https://gitlab/mr/7"})))
        .expect(1)
        .mount(&gitlab)
        .await;

    let kit = ToolKit {
        workspace: ws.clone(),
        tracker: Some(Arc::new(JiraClient::new(&jira.uri(), "bot@example.com", "tok"))),
        forge: Some(Arc::new(GitLabClient::new(&gitlab.uri(), "tok", "grp/proj"))),
        git_token: None,
        git_author: ("bot".into(), "bot@example.com".into()),
        sandbox: None,
        test_image: "rust:1".into(),
    };
    let mut tools = ToolRegistry::new();
    kit.register(&mut tools);

    let llm = Scripted(Mutex::new(vec![
        ChatResponse { content: "1. lire 2. coder 3. MR".into(), tool_calls: vec![] },
        ChatResponse {
            content: String::new(),
            tool_calls: vec![
                call("issue_get", json!({"key": "PROJ-123"})),
                call("git_create_branch", json!({"name": "feat/jira-123"})),
                call("fs_write", json!({"path": "README.md", "content": "# demo\n\nMis à jour.\n"})),
                call("git_commit", json!({"message": "feat: PROJ-123 readme"})),
                call("git_push", json!({"branch": "feat/jira-123"})),
                call("pr_create", json!({"title": "PROJ-123", "source_branch": "feat/jira-123", "target_branch": main_branch})),
                call("issue_comment", json!({"key": "PROJ-123", "body": "MR ouverte"})),
            ],
        },
        ChatResponse { content: "terminé".into(), tool_calls: vec![] },
    ]));
    let runner = AgentRunner {
        llm: &llm,
        config: AgentConfig { model: "m".into(), temperature: 0.0, system_prompt: "dev".into(), max_iterations: 5, light_model: None },
        tools,
        events: None,
        deltas: None,
    };
    let out = runner.run("Traite PROJ-123").await.unwrap();

    assert!(out.completed);
    let failures: Vec<_> = out
        .trace
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Observation { name, output, is_error: true } => Some(format!("{name}: {output}")),
            _ => None,
        })
        .collect();
    assert!(failures.is_empty(), "tool failures: {failures:?}");

    assert_eq!(ws.read_file("README.md").await.unwrap(), "# demo\n\nMis à jour.\n");
    let pushed = git2::Repository::open_bare(&origin).unwrap();
    assert!(pushed.find_reference("refs/heads/feat/jira-123").is_ok(), "branch not pushed to origin");
    // Les `expect(1)` des mocks sont vérifiés à la destruction des serveurs.
}

/// Bibliothèque partagée : un clone suit ce qu'un autre poste publie, et abandonne ses modifications locales.
#[tokio::test]
async fn clone_follows_what_another_clone_publishes() {
    let tmp = tempfile::tempdir().unwrap();
    let (remote, a, b) = (tmp.path().join("remote.git"), tmp.path().join("a"), tmp.path().join("b"));
    std::fs::create_dir_all(&a).unwrap();
    let author = LocalGit::init(&a).await.unwrap();
    std::fs::write(a.join("un.agentforge.json"), "{}").unwrap();
    author.commit_all("premier", "Test", "test@localhost").await.unwrap();
    let branch = author.current_branch().await.unwrap();
    git2::Repository::init_bare(&remote).unwrap().set_head(&format!("refs/heads/{branch}")).unwrap();
    let url = remote.to_string_lossy().into_owned();
    author.add_remote("origin", &url).await.unwrap();
    author.push(&branch, None).await.unwrap();

    let reader = LocalGit::clone_repo(&url, &b, None).await.unwrap();
    assert!(b.join("un.agentforge.json").is_file());

    std::fs::write(a.join("deux.agentforge.json"), "{}").unwrap();
    author.commit_all("second", "Test", "test@localhost").await.unwrap();
    author.push(&branch, None).await.unwrap();
    std::fs::write(b.join("un.agentforge.json"), "modifié localement").unwrap();

    reader.update(None).await.unwrap();
    assert!(b.join("deux.agentforge.json").is_file());
    assert_eq!(std::fs::read_to_string(b.join("un.agentforge.json")).unwrap(), "{}");
}
