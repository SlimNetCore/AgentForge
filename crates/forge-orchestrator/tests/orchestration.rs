#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use forge_connectors::tracker::{Issue, IssueTracker};
use forge_connectors::ConnectorResult;
use forge_core::models::*;
use forge_db::Db;
use forge_orchestrator::*;
use serde_json::json;

type Responder = Box<dyn Fn(&AgentRequest, usize) -> Result<String, String> + Send + Sync>;

/// Exécuteur scripté : la réponse dépend de l'agent (par nom) et du n-ième appel.
struct Fake {
    responder: Responder,
    calls: Mutex<HashMap<String, usize>>,
    log: Mutex<Vec<(String, String)>>,
}
impl Fake {
    fn new(f: impl Fn(&AgentRequest, usize) -> Result<String, String> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { responder: Box::new(f), calls: Mutex::default(), log: Mutex::default() })
    }
    fn inputs_of(&self, agent: &str) -> Vec<String> {
        self.log.lock().unwrap().iter().filter(|(a, _)| a == agent).map(|(_, i)| i.clone()).collect()
    }
}
#[async_trait]
impl AgentExecutor for Fake {
    async fn execute(&self, req: AgentRequest) -> OrchestratorResult<String> {
        let n = {
            let mut c = self.calls.lock().unwrap();
            let e = c.entry(req.agent.name.clone()).or_insert(0);
            *e += 1;
            *e
        };
        self.log.lock().unwrap().push((req.agent.name.clone(), req.input.clone()));
        (self.responder)(&req, n).map_err(|message| OrchestratorError::Agent { agent: req.agent.name.clone(), message })
    }
}

async fn agent(db: &Db, name: &str) -> Agent {
    db.create_agent(&Agent { version: 1,
        id: String::new(), name: name.into(), role: name.into(), system_prompt: String::new(),
        provider: LlmProvider::Ollama, model: "m".into(), temperature: 0.0, max_iterations: 5,
        pos_x: 0.0, pos_y: 0.0, created_at: Utc::now(), updated_at: Utc::now(),
    })
    .await
    .unwrap()
}

async fn pipeline(db: &Db, trigger: serde_json::Value) -> Pipeline {
    db.create_pipeline(&Pipeline { version: 1,
        id: String::new(), name: "p".into(), description: String::new(), enabled: true, trigger,
        created_at: Utc::now(),
    })
    .await
    .unwrap()
}

async fn link(db: &Db, p: &Pipeline, from: &Agent, to: &Agent, kind: EdgeKind, max: i64) {
    db.add_pipeline_agent(&p.id, &from.id).await.unwrap();
    db.add_pipeline_agent(&p.id, &to.id).await.unwrap();
    db.add_edge(&PipelineEdge {
        id: String::new(), pipeline_id: p.id.clone(), from_agent_id: from.id.clone(),
        to_agent_id: to.id.clone(), kind, max_iterations: max, condition: None,
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn sequential_and_parallel_levels_pass_outputs_downstream() {
    let db = Db::open_in_memory().await.unwrap();
    let (po, dev, qa, rel) = (agent(&db, "po").await, agent(&db, "dev").await, agent(&db, "qa").await, agent(&db, "release").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &po, &dev, EdgeKind::Delegation, 1).await;
    link(&db, &p, &po, &qa, EdgeKind::Parallel, 1).await;
    link(&db, &p, &dev, &rel, EdgeKind::Delegation, 1).await;
    link(&db, &p, &qa, &rel, EdgeKind::Delegation, 1).await;

    let fake = Fake::new(|r, _| Ok(format!("sortie-{}", r.agent.name)));
    let bus = MessageBus::default();
    let mut rx = bus.subscribe();
    let orch = Orchestrator::new(db.clone(), fake.clone(), bus, 2);
    let task = orch.run_pipeline(&p.id, "t", None, "TACHE").await.unwrap();

    assert_eq!(task.status, TaskStatus::Succeeded);
    let release_input = &fake.inputs_of("release")[0];
    assert!(release_input.contains("sortie-dev") && release_input.contains("sortie-qa") && release_input.starts_with("TACHE"));
    assert_eq!(task.output.unwrap()["outputs"]["release"], "sortie-release");
    // 4 messages spec (po->dev, po->qa, dev->release, qa->release) persistés et diffusés.
    assert_eq!(db.list_messages(&task.id).await.unwrap().len(), 4);
    let mut events = 0;
    while let Ok(e) = rx.try_recv() {
        if matches!(e, BusEvent::Message { .. }) { events += 1; }
    }
    assert_eq!(events, 4);
}

#[tokio::test]
async fn dev_reviewer_loop_until_approval() {
    let db = Db::open_in_memory().await.unwrap();
    let (dev, rev) = (agent(&db, "dev").await, agent(&db, "reviewer").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &dev, &rev, EdgeKind::Review, 3).await;

    // Le relecteur rejette la 1re version et approuve la 2e.
    let fake = Fake::new(|r, n| match (r.agent.name.as_str(), n) {
        ("dev", 1) => Ok("code v1".into()),
        ("dev", _) => Ok("code v2".into()),
        ("reviewer", 1) => Ok("REJECTED\nmanque un test".into()),
        _ => Ok("APPROVED\nok".into()),
    });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 1);
    let task = orch.run_pipeline(&p.id, "t", None, "TACHE").await.unwrap();

    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(task.output.unwrap()["outputs"]["dev"], "code v2");
    assert!(fake.inputs_of("dev")[1].contains("manque un test"), "feedback must reach the author");
    let kinds: Vec<_> = db.list_messages(&task.id).await.unwrap().iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [MessageKind::Request, MessageKind::Rejection, MessageKind::Request, MessageKind::Approval]);
}

#[tokio::test]
async fn review_loop_is_bounded_by_max_iterations() {
    let db = Db::open_in_memory().await.unwrap();
    let (dev, rev) = (agent(&db, "dev").await, agent(&db, "reviewer").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &dev, &rev, EdgeKind::Review, 2).await;

    let fake = Fake::new(|r, _| if r.agent.name == "dev" { Ok("code".into()) } else { Ok("REJECTED\nnon".into()) });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 1);
    let task = orch.run_pipeline(&p.id, "t", None, "T").await.unwrap();

    assert_eq!(task.status, TaskStatus::Failed);
    assert!(task.error.unwrap().contains("not approved after 2"));
    assert_eq!(fake.inputs_of("reviewer").len(), 2, "exactly max_iterations reviews");
}

#[tokio::test]
async fn agent_failure_fails_the_task() {
    let db = Db::open_in_memory().await.unwrap();
    let (a, b) = (agent(&db, "a").await, agent(&db, "b").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &a, &b, EdgeKind::Delegation, 1).await;
    let fake = Fake::new(|r, _| if r.agent.name == "a" { Err("boom".into()) } else { Ok("x".into()) });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 1);
    let task = orch.run_pipeline(&p.id, "t", None, "T").await.unwrap();
    assert_eq!(task.status, TaskStatus::Failed);
    assert!(fake.inputs_of("b").is_empty(), "downstream agent must not run");
}

/// Pipeline à objectif : le vérificateur répond NOT_MET au 1er tour, MET au 2e ; le pipeline repart une fois,
/// avec le travail restant dans la consigne.
#[tokio::test]
async fn goal_not_met_reruns_pipeline_with_remaining_work_then_succeeds() {
    let db = Db::open_in_memory().await.unwrap();
    let (worker, judge) = (agent(&db, "worker").await, agent(&db, "judge").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &worker, &judge, EdgeKind::Delegation, 1).await;
    db.set_setting(&format!("pipeline_goal:{}", p.id), &json!({"goal": "tout refactorer", "rounds": 3, "judge": judge.id})).await.unwrap();
    // Le juge est aussi un nœud du pipeline : on ne compte que ses appels de vérification.
    let checks = std::sync::atomic::AtomicUsize::new(0);
    let fake = Fake::new(move |r, _| {
        if r.input.contains("vérificateur") {
            let n = checks.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            return Ok(if n == 1 { "NOT_MET
reste : module B".into() } else { "MET".into() });
        }
        Ok(format!("sortie-{}", r.agent.name))
    });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 2);
    let task = orch.run_pipeline(&p.id, "t", None, "TACHE").await.unwrap();
    assert_eq!(task.status, TaskStatus::Succeeded, "{:?}", task.error);
    let inputs = fake.inputs_of("worker");
    assert_eq!(inputs.len(), 2, "le pipeline doit repartir une fois");
    assert!(inputs[1].contains("reste : module B"));
}

/// Objectif jamais atteint : la tâche échoue avec le reste à faire, au lieu de se déclarer réussie.
#[tokio::test]
async fn goal_never_met_fails_the_task_after_the_round_limit() {
    let db = Db::open_in_memory().await.unwrap();
    let (worker, judge) = (agent(&db, "worker").await, agent(&db, "judge").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &worker, &judge, EdgeKind::Delegation, 1).await;
    db.set_setting(&format!("pipeline_goal:{}", p.id), &json!({"goal": "g", "rounds": 2, "judge": judge.id})).await.unwrap();
    let fake = Fake::new(|r, _| if r.input.contains("vérificateur") { Ok("NOT_MET
encore X".into()) } else { Ok("ok".into()) });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 2);
    let task = orch.run_pipeline(&p.id, "t", None, "T").await.unwrap();
    assert_eq!(task.status, TaskStatus::Failed);
    assert!(task.error.unwrap().contains("encore X"));
    assert_eq!(fake.inputs_of("worker").len(), 2);
}

/// Mode harnais : la plateforme est le chef d'orchestre (agent virtuel) ; elle repère le point d'entrée et décrit
/// le pipeline ; aucun agent du pipeline n'est lancé par le moteur (l'orchestrateur délègue lui-même).
#[tokio::test]
async fn harness_mode_makes_the_platform_the_lead_and_detects_the_entry_point() {
    type Call = (String, String, String, Option<Vec<String>>);
    struct Spy(Arc<Mutex<Vec<Call>>>);
    #[async_trait]
    impl AgentExecutor for Spy {
        async fn execute(&self, r: AgentRequest) -> OrchestratorResult<String> {
            self.0.lock().unwrap().push((r.agent.id.clone(), r.agent.system_prompt.clone(), r.input.clone(), r.delegates.clone()));
            Ok("tout est fait".into())
        }
    }
    let db = Db::open_in_memory().await.unwrap();
    let (first, second) = (agent(&db, "premier").await, agent(&db, "second").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &first, &second, EdgeKind::Delegation, 1).await;
    db.set_setting(&format!("pipeline_mode:{}", p.id), &json!({"mode": "harness", "max_turns": 50})).await.unwrap();
    let seen = Arc::new(Mutex::new(Vec::<Call>::new()));
    let orch = Orchestrator::new(db.clone(), Arc::new(Spy(seen.clone())), MessageBus::default(), 2);
    let task = orch.run_pipeline(&p.id, "t", None, "TACHE").await.unwrap();
    assert_eq!(task.status, TaskStatus::Succeeded, "{:?}", task.error);
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "seul l'orchestrateur est lancé");
    let (id, system, input, delegates) = &calls[0];
    assert_eq!(id, ORCHESTRATOR_ID);
    assert!(system.contains("Point(s) d'entrée détecté(s) : premier.") && system.contains("« premier » puis « second »"), "{system}");
    assert!(input.contains("TACHE"));
    assert_eq!(delegates.as_ref().map(Vec::len), Some(2), "il peut déléguer à tout le pipeline");
    assert_eq!(task.output.unwrap()["outputs"][ORCHESTRATOR_NAME], "tout est fait");
}

struct FakeTracker(Vec<Issue>);
#[async_trait]
impl IssueTracker for FakeTracker {
    async fn get_issue(&self, _: &str) -> ConnectorResult<Issue> { Ok(self.0[0].clone()) }
    async fn search(&self, _: &str, _: u32) -> ConnectorResult<Vec<Issue>> { Ok(self.0.clone()) }
    async fn transition(&self, _: &str, _: &str) -> ConnectorResult<()> { Ok(()) }
    async fn add_comment(&self, _: &str, _: &str) -> ConnectorResult<()> { Ok(()) }
    async fn create_subtask(&self, _: &str, _: &str, _: &str) -> ConnectorResult<Issue> { Ok(self.0[0].clone()) }
}

#[tokio::test]
async fn scheduler_triggers_each_ticket_once() {
    let db = Db::open_in_memory().await.unwrap();
    let solo = agent(&db, "solo").await;
    let p = pipeline(&db, json!({"type": "jira_poll", "jql": "project = X", "interval_secs": 0})).await;
    db.add_pipeline_agent(&p.id, &solo.id).await.unwrap();

    let fake = Fake::new(|_, _| Ok("ok".into()));
    let orch = Orchestrator::new(db.clone(), fake, MessageBus::default(), 2);
    let issue = |k: &str| Issue { key: k.into(), summary: "s".into(), description: "d".into(), status: "To Do".into(), issue_type: "Bug".into() };
    let sched = Scheduler::new(orch, Arc::new(FakeTracker(vec![issue("P-1"), issue("P-2")])), Duration::from_secs(1));

    let mut last = HashMap::new();
    assert_eq!(sched.poll_once(&mut last).await.unwrap(), 2);
    assert_eq!(sched.poll_once(&mut last).await.unwrap(), 0, "already-handled tickets are skipped");

    // Les exécutions tournent en arrière-plan : on attend leur fin.
    for _ in 0..100 {
        let tasks = db.list_tasks(10).await.unwrap();
        if tasks.len() == 2 && tasks.iter().all(|t| t.status == TaskStatus::Succeeded) { return; }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("tasks did not complete: {:?}", db.list_tasks(10).await.unwrap().iter().map(|t| t.status).collect::<Vec<_>>());
}

#[tokio::test]
async fn failed_run_resumes_without_replaying_finished_agents() {
    let db = Db::open_in_memory().await.unwrap();
    let (a, b) = (agent(&db, "a").await, agent(&db, "b").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &a, &b, EdgeKind::Delegation, 1).await;
    // `b` échoue à son premier appel puis réussit.
    let fake = Fake::new(|r, n| if r.agent.name == "b" && n == 1 { Err("panne".into()) } else { Ok(format!("ok-{}", r.agent.name)) });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 2);

    let task = orch.run_pipeline(&p.id, "t", None, "T").await.unwrap();
    assert_eq!(task.status, TaskStatus::Failed);
    let task = orch.resume_task(&task.id, None).await.unwrap();
    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(fake.inputs_of("a").len(), 1, "a ne doit pas être rejoué");
    assert_eq!(fake.inputs_of("b").len(), 2);

    // Relance explicite à partir de `a` : tout est rejoué.
    let task = orch.resume_task(&task.id, Some(&a.id)).await.unwrap();
    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(fake.inputs_of("a").len(), 2);
}

#[tokio::test]
async fn human_approval_pauses_then_rejects_and_approves_with_edit() {
    let db = Db::open_in_memory().await.unwrap();
    let (a, b) = (agent(&db, "a").await, agent(&db, "b").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &a, &b, EdgeKind::Approval, 1).await;
    let fake = Fake::new(|r, n| Ok(format!("{}-v{n}", r.agent.name)));
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 2);

    let task = orch.create_task(&p.id, "t", None, "T").await.unwrap();
    let (o, t) = (orch.clone(), task.clone());
    let run = tokio::spawn(async move { o.execute_task(&t).await });

    let wait_pending = |orch: Arc<Orchestrator>, content: &'static str| async move {
        for _ in 0..200 {
            if orch.pending_approvals().iter().any(|p| p.content == content) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("validation « {content} » jamais demandée");
    };
    wait_pending(orch.clone(), "a-v1").await;
    assert!(fake.inputs_of("b").is_empty(), "b ne doit pas démarrer avant la validation");

    assert!(orch.decide(&task.id, &a.id, HumanDecision::Reject { feedback: "plus court".into() }));
    wait_pending(orch.clone(), "a-v2").await;
    assert!(fake.inputs_of("a")[1].contains("plus court"));

    assert!(orch.decide(&task.id, &a.id, HumanDecision::Approve { edited: Some("texte corrigé".into()) }));
    let done = run.await.unwrap().unwrap();
    assert_eq!(done.status, TaskStatus::Succeeded);
    assert!(fake.inputs_of("b")[0].contains("texte corrigé"));
}

#[tokio::test]
async fn running_task_can_be_cancelled() {
    let db = Db::open_in_memory().await.unwrap();
    let (a, b) = (agent(&db, "a").await, agent(&db, "b").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &a, &b, EdgeKind::Approval, 1).await;
    let fake = Fake::new(|r, _| Ok(r.agent.name.clone()));
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 2);
    let task = orch.create_task(&p.id, "t", None, "T").await.unwrap();
    let (o, t) = (orch.clone(), task.clone());
    let run = tokio::spawn(async move { o.execute_task(&t).await });
    for _ in 0..200 {
        if !orch.pending_approvals().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(orch.cancel(&task.id));
    let done = run.await.unwrap().unwrap();
    assert_eq!(done.status, TaskStatus::Cancelled);
    assert!(orch.pending_approvals().is_empty());
    assert!(!orch.cancel(&task.id));
}

#[tokio::test]
async fn single_agent_test_run_and_versions_and_tool_policy() {
    let db = Db::open_in_memory().await.unwrap();
    let a = agent(&db, "solo").await;
    let fake = Fake::new(|r, _| Ok(format!("réponse de {} ({})", r.agent.name, r.agent.model)));
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 2);

    // Banc d'essai : c'est la configuration fournie (brouillon) qui est exécutée.
    let draft = Agent { model: "variante".into(), ..a.clone() };
    let task = orch.create_agent_task(&draft, "Essai", "consigne").await.unwrap();
    let done = orch.execute_agent_task(&task, draft).await.unwrap();
    assert_eq!(done.status, TaskStatus::Succeeded);
    assert_eq!(done.output.unwrap()["outputs"]["solo"], "réponse de solo (variante)");

    // Agent virtuel (assistant) : la tâche ne référence pas une ligne `agents` inexistante.
    let virtual_agent = Agent { id: forge_orchestrator::ASSISTANT_ID.into(), name: "Assistant".into(), ..a.clone() };
    let task = orch.create_agent_task(&virtual_agent, "Assistant", "bonjour").await.unwrap();
    assert_eq!(task.agent_id, None);

    // Politique d'outils : absente = tout ; liste vide = aucun.
    assert_eq!(db.agent_tools(&a.id).await.unwrap(), None);
    db.set_agent_tools(&a.id, Some(&["fs_read".to_owned()])).await.unwrap();
    assert_eq!(db.agent_tools(&a.id).await.unwrap(), Some(vec!["fs_read".to_owned()]));
    db.set_agent_tools(&a.id, None).await.unwrap();
    assert_eq!(db.agent_tools(&a.id).await.unwrap(), None);

    // Versions : pas de doublon consécutif, plus récente d'abord.
    db.add_version("agent", &a.id, "", "v1").await.unwrap();
    db.add_version("agent", &a.id, "", "v1").await.unwrap();
    db.add_version("agent", &a.id, "x", "v2").await.unwrap();
    let versions = db.list_versions("agent", &a.id).await.unwrap();
    assert_eq!(versions.iter().map(|v| v.content.as_str()).collect::<Vec<_>>(), vec!["v2", "v1"]);
    assert_eq!(db.get_version(&versions[0].id).await.unwrap().label, "x");
}

#[tokio::test]
async fn conditional_branches_route_on_upstream_output() {
    let db = Db::open_in_memory().await.unwrap();
    let (tri, urgent, normal, fin) = (agent(&db, "tri").await, agent(&db, "urgent").await, agent(&db, "normal").await, agent(&db, "fin").await);
    let p = pipeline(&db, json!({})).await;
    let cond = |db: Db, p: Pipeline, from: Agent, to: Agent, c: Option<&'static str>| async move {
        db.add_pipeline_agent(&p.id, &from.id).await.unwrap();
        db.add_pipeline_agent(&p.id, &to.id).await.unwrap();
        db.add_edge(&PipelineEdge {
            id: String::new(), pipeline_id: p.id.clone(), from_agent_id: from.id.clone(), to_agent_id: to.id.clone(),
            kind: EdgeKind::Delegation, max_iterations: 1, condition: c.map(str::to_owned),
        })
        .await
        .unwrap();
    };
    cond(db.clone(), p.clone(), tri.clone(), urgent.clone(), Some("contains:URGENT")).await;
    cond(db.clone(), p.clone(), tri.clone(), normal.clone(), Some("not_contains:urgent")).await;
    cond(db.clone(), p.clone(), urgent.clone(), fin.clone(), None).await;
    cond(db.clone(), p.clone(), normal.clone(), fin.clone(), None).await;

    let fake = Fake::new(|r, _| Ok(if r.agent.name == "tri" { "Classement : urgent".into() } else { format!("fait-{}", r.agent.name) }));
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 2);
    let task = orch.run_pipeline(&p.id, "t", None, "T").await.unwrap();
    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(fake.inputs_of("urgent").len(), 1);
    assert!(fake.inputs_of("normal").is_empty(), "la branche normale doit être ignorée");
    // Le nœud de fusion tourne avec la seule branche active.
    let fin_in = &fake.inputs_of("fin")[0];
    assert!(fin_in.contains("fait-urgent") && !fin_in.contains("Sortie de normal"));
    assert_eq!(task.output.unwrap()["outputs"]["fin"], "fait-fin");
}

#[tokio::test]
async fn agent_memory_and_stats_are_stored_and_aggregated() {
    let db = Db::open_in_memory().await.unwrap();
    let a = agent(&db, "mem").await;
    let n1 = db.add_memory(&a.id, "  Le client préfère le tutoiement.  ").await.unwrap();
    db.add_memory(&a.id, "Toujours livrer en Markdown.").await.unwrap();
    assert_eq!(n1.content, "Le client préfère le tutoiement.");
    db.update_memory(&n1.id, "Le client préfère le vouvoiement.").await.unwrap();
    let notes = db.list_memories(&a.id).await.unwrap();
    assert_eq!(notes.iter().map(|n| n.content.as_str()).collect::<Vec<_>>(), vec!["Le client préfère le vouvoiement.", "Toujours livrer en Markdown."]);
    db.delete_memory(&n1.id).await.unwrap();
    assert_eq!(db.list_memories(&a.id).await.unwrap().len(), 1);

    // Statistiques à partir des traces.
    let p = pipeline(&db, json!({})).await;
    let task = db.create_task(&Task {
        id: String::new(), pipeline_id: Some(p.id.clone()), agent_id: None, title: "t".into(), external_ref: None,
        status: TaskStatus::Pending, input: json!({}), output: None, error: None, created_at: Utc::now(), finished_at: None,
    }).await.unwrap();
    let step = |kind: &str, content: &str, is_error: bool| AgentStep {
        id: forge_db::new_id(), task_id: task.id.clone(), agent_id: a.id.clone(), seq: 1, kind: kind.into(), name: None,
        content: content.into(), is_error, created_at: Utc::now(),
    };
    for s in [
        step("input", "x", false),
        step("tool_call", "{}", false),
        step("observation", "boom", true),
        step("decision", "d", false),
        step("usage", r#"{"input_tokens":100,"output_tokens":40,"cost_usd":0.5}"#, false),
        step("usage", r#"{"input_tokens":10,"output_tokens":5,"cost_usd":null}"#, false),
    ] {
        db.append_step(&s).await.unwrap();
    }
    let stats = db.agent_stats().await.unwrap();
    let s = stats.iter().find(|s| s.agent_id == a.id).unwrap();
    assert_eq!((s.runs, s.tool_calls, s.decisions, s.errors), (1, 1, 1, 1));
    assert_eq!((s.input_tokens, s.output_tokens, s.cost_usd), (110, 45, Some(0.5)));
}

#[tokio::test]
async fn map_link_runs_the_agent_once_per_item_and_joins_in_order() {
    let db = Db::open_in_memory().await.unwrap();
    let (planner, worker) = (agent(&db, "plan").await, agent(&db, "worker").await);
    let p = pipeline(&db, json!({})).await;
    link(&db, &p, &planner, &worker, EdgeKind::Map, 1).await;
    let fake = Fake::new(|r, _| {
        if r.agent.name == "plan" {
            return Ok("Chapitres :\n- Le départ\n- La forêt\n- Le retour".into());
        }
        let item = r.input.split("# Élément à traiter").nth(1).unwrap_or("").lines().nth(1).unwrap_or("").to_owned();
        Ok(format!("texte de « {item} »"))
    });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 2);
    let task = orch.run_pipeline(&p.id, "t", None, "T").await.unwrap();
    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(fake.inputs_of("worker").len(), 3, "un passage par élément");
    let out = task.output.unwrap()["outputs"]["worker"].as_str().unwrap().to_owned();
    let (a, b, c) = (out.find("« Le départ »").unwrap(), out.find("« La forêt »").unwrap(), out.find("« Le retour »").unwrap());
    assert!(a < b && b < c, "résultats assemblés dans l'ordre : {out}");
    assert!(out.contains("## Élément 2 — La forêt"));
}

async fn link_if(db: &Db, p: &Pipeline, from: &Agent, to: &Agent, kind: EdgeKind, max: i64, condition: &str) {
    db.add_pipeline_agent(&p.id, &from.id).await.unwrap();
    db.add_pipeline_agent(&p.id, &to.id).await.unwrap();
    db.add_edge(&PipelineEdge {
        id: String::new(), pipeline_id: p.id.clone(), from_agent_id: from.id.clone(),
        to_agent_id: to.id.clone(), kind, max_iterations: max, condition: Some(condition.into()),
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn loop_edge_repeats_until_the_stop_condition_is_met() {
    let db = Db::open_in_memory().await.unwrap();
    let (dev, tester) = (agent(&db, "dev").await, agent(&db, "tester").await);
    let p = pipeline(&db, json!({})).await;
    link_if(&db, &p, &dev, &tester, EdgeKind::Loop, 5, "contains:TESTS OK").await;

    // Le testeur ne valide qu'au troisième passage ; le dev reprend avec son retour à chaque fois.
    let fake = Fake::new(|r, n| match (r.agent.name.as_str(), n) {
        ("dev", k) => Ok(format!("code v{k}")),
        ("tester", 3) => Ok("TESTS OK".into()),
        ("tester", k) => Ok(format!("échec {k}")),
        _ => unreachable!(),
    });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 1);
    let task = orch.run_pipeline(&p.id, "t", None, "TACHE").await.unwrap();

    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(fake.inputs_of("tester").len(), 3);
    assert_eq!(fake.inputs_of("dev").len(), 3, "le dev reprend après chaque échec, pas après le succès");
    assert!(fake.inputs_of("dev")[1].contains("échec 1"));
    assert_eq!(task.output.unwrap()["outputs"]["dev"], "code v3");
}

#[tokio::test]
async fn loop_edge_reaching_the_round_limit_keeps_the_last_result_without_failing() {
    let db = Db::open_in_memory().await.unwrap();
    let (dev, tester) = (agent(&db, "dev").await, agent(&db, "tester").await);
    let p = pipeline(&db, json!({})).await;
    link_if(&db, &p, &dev, &tester, EdgeKind::Loop, 2, "contains:JAMAIS").await;

    let fake = Fake::new(|r, n| Ok(format!("{}-{n}", r.agent.name)));
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 1);
    let task = orch.run_pipeline(&p.id, "t", None, "TACHE").await.unwrap();

    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(fake.inputs_of("tester").len(), 2);
    assert_eq!(task.output.unwrap()["outputs"]["dev"], "dev-2");
}

#[tokio::test]
async fn dialogue_edge_alternates_both_agents_and_returns_the_conversation() {
    let db = Db::open_in_memory().await.unwrap();
    let (a, b) = (agent(&db, "pro").await, agent(&db, "con").await);
    let p = pipeline(&db, json!({})).await;
    link_if(&db, &p, &a, &b, EdgeKind::Dialogue, 2, "contains:ACCORD").await;

    let fake = Fake::new(|r, n| match (r.agent.name.as_str(), n) {
        ("pro", 1) => Ok("thèse".into()),
        ("con", 1) => Ok("objection".into()),
        ("pro", 2) => Ok("réponse".into()),
        ("con", 2) => Ok("ACCORD trouvé".into()),
        _ => Ok("de trop".into()),
    });
    let orch = Orchestrator::new(db.clone(), fake.clone(), MessageBus::default(), 1);
    let task = orch.run_pipeline(&p.id, "t", None, "TACHE").await.unwrap();

    assert_eq!(task.status, TaskStatus::Succeeded);
    let out = task.output.unwrap()["outputs"]["pro"].as_str().unwrap().to_owned();
    for part in ["thèse", "objection", "réponse", "ACCORD trouvé"] {
        assert!(out.contains(part), "{out}");
    }
    assert!(!out.contains("de trop"), "l'échange s'arrête à la condition : {out}");
    assert!(out.find("objection").unwrap() < out.find("réponse").unwrap());
}

#[tokio::test]
async fn breakpoint_pauses_before_the_agent_lets_the_input_be_edited_and_steps() {
    use forge_orchestrator::{debug, AgentRequest, HumanGate};
    let db = Db::open_in_memory().await.unwrap();
    let (a, b) = (agent(&db, "A").await, agent(&db, "B").await);
    let p = pipeline(&db, json!({})).await;
    let task = db.create_task(&Task {
        id: String::new(), pipeline_id: Some(p.id.clone()), agent_id: None, title: "t".into(), external_ref: None,
        status: TaskStatus::Pending, input: json!({}), output: None, error: None, created_at: Utc::now(), finished_at: None,
    }).await.unwrap();
    db.set_setting(&format!("breakpoints:{}", p.id), &json!({"agents": [a.id]})).await.unwrap();
    let gate = HumanGate::new(None);
    let answer = |text: &'static str| {
        let gate = gate.clone();
        async move {
            let id = loop {
                if let Some(r) = gate.pending().first() {
                    assert_eq!(r.kind, debug::BREAKPOINT_KIND);
                    break r.id.clone();
                }
                tokio::task::yield_now().await;
            };
            assert!(gate.answer(&id, text.into()));
        }
    };

    // Point d'arrêt sur A : la consigne corrigée remplace l'originale, et « step » arme le pas à pas.
    let mut req = AgentRequest { task_id: task.id.clone(), agent: a.clone(), input: "consigne".into(), delegates: None };
    let (res, ()) = tokio::join!(debug::pause(&db, &gate, &mut req), answer(r#"{"action":"step","input":"consigne corrigée"}"#));
    assert!(res.is_ok());
    assert_eq!(req.input, "consigne corrigée");

    // B n'a pas de point d'arrêt mais l'exécution est en pas à pas : pause, puis « continue » le désarme.
    let mut req_b = AgentRequest { task_id: task.id.clone(), agent: b.clone(), input: "suite".into(), delegates: None };
    let (res, ()) = tokio::join!(debug::pause(&db, &gate, &mut req_b), answer(r#"{"action":"continue"}"#));
    assert!(res.is_ok());
    assert_eq!(req_b.input, "suite");
    // Plus de pas à pas : B passe sans pause (aucune demande en attente, l'appel revient tout de suite).
    assert!(debug::pause(&db, &gate, &mut req_b).await.is_ok());
    assert!(gate.pending().is_empty());

    // « stop » sur A interrompt l'exécution.
    let (res, ()) = tokio::join!(debug::pause(&db, &gate, &mut req), answer(r#"{"action":"stop"}"#));
    assert!(res.unwrap_err().contains("arrêtée"));
}

/// Pipeline fait uniquement de nœuds non-IA, exécuté par le vrai exécuteur : aucun modèle n'est appelé.
#[tokio::test]
async fn non_ai_nodes_transform_branch_and_skip_the_other_side() {
    let db = Db::open_in_memory().await.unwrap();
    let p = pipeline(&db, json!({})).await;
    let node = |name: &'static str, cfg: NodeConfig| {
        let (db, pid) = (db.clone(), p.id.clone());
        async move {
            let a = agent(&db, name).await;
            db.set_agent_options(&a.id, &AgentOptions { node: Some(cfg), ..AgentOptions::default() }).await.unwrap();
            db.add_pipeline_agent(&pid, &a.id).await.unwrap();
            a
        }
    };
    let extract = node("Extraire", NodeConfig::Transform { template: r#"{"client": "{{tache}}", "total": 150}"#.into() }).await;
    let gate = node("Seuil", NodeConfig::Condition { rule: "total > 100".into() }).await;
    let big = node("Gros", NodeConfig::Transform { template: "gros montant pour {{sortie.client}} : {{sortie.total}}".into() }).await;
    let small = node("Petit", NodeConfig::Transform { template: "petit montant".into() }).await;
    for (from, to, condition) in [(&extract, &gate, None), (&gate, &big, Some("[[VRAI]]")), (&gate, &small, Some("[[FAUX]]"))] {
        db.add_edge(&PipelineEdge {
            id: String::new(),
            pipeline_id: p.id.clone(),
            from_agent_id: from.id.clone(),
            to_agent_id: to.id.clone(),
            kind: EdgeKind::Delegation,
            max_iterations: 1,
            condition: condition.map(str::to_owned),
        })
        .await
        .unwrap();
    }
    let executor = LlmAgentExecutor {
        db: db.clone(),
        secrets: forge_core::secrets::SecretStore::new(),
        tools: forge_core::runtime::ToolRegistry::new(),
        tool_provider: None,
        skills_dir: None,
        auto_approve_skills: false,
        bus: None,
        human: None,
        personal: None,
    };
    let orch = Orchestrator::new(db.clone(), Arc::new(executor), MessageBus::default(), 2);
    let task = orch.create_task(&p.id, "t", None, "Durand").await.unwrap();
    orch.execute_task(&task).await.unwrap();
    let done = db.get_task(&task.id).await.unwrap();
    assert_eq!(done.status, TaskStatus::Succeeded, "{:?}", done.error);
    let out = done.output.unwrap().to_string();
    assert!(out.contains("gros montant pour Durand : 150"), "{out}");
    assert!(!out.contains("petit montant"), "{out}");
    // Chaque nœud laisse sa trace (consigne et résultat) ; la branche écartée n'a rien exécuté.
    let steps = db.list_steps(&task.id).await.unwrap();
    assert_eq!(steps.iter().filter(|s| s.agent_id == gate.id).map(|s| s.kind.as_str()).collect::<Vec<_>>(), vec!["input", "final"]);
    assert!(steps.iter().all(|s| s.agent_id != small.id));
}

#[tokio::test]
async fn pipeline_memory_is_shared_deduplicated_and_cleared() {
    let db = Db::open_in_memory().await.unwrap();
    let p = pipeline(&db, serde_json::json!({})).await;
    let first = db.add_pipeline_memory(&p.id, "  La branche main est protégée.  ", "Alice", Some("t1")).await.unwrap();
    assert_eq!(first.content, "La branche main est protégée.");
    // Un second agent qui note le même fait ne crée pas de doublon.
    let again = db.add_pipeline_memory(&p.id, "La branche main est protégée.", "QA", Some("t2")).await.unwrap();
    assert_eq!(again.id, first.id);
    db.add_pipeline_memory(&p.id, "Docker est requis pour les tests.", "Vous", None).await.unwrap();
    db.update_pipeline_memory(&first.id, "La branche main est protégée : passer par une MR.").await.unwrap();
    let notes = db.list_pipeline_memories(&p.id).await.unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!((notes[0].author.as_str(), notes[0].content.as_str()), ("Alice", "La branche main est protégée : passer par une MR."));
    assert_eq!(notes[1].task_id, None);
    assert_eq!(db.clear_pipeline_memories(&p.id).await.unwrap(), 2);
    assert!(db.list_pipeline_memories(&p.id).await.unwrap().is_empty());
}

/// Un nœud « sous-pipeline » lance un autre pipeline comme une étape, même quand une seule exécution
/// simultanée est permise ; un pipeline qui se rappelle lui-même est refusé.
#[tokio::test]
async fn subpipeline_node_runs_another_pipeline_as_one_step() {
    let db = Db::open_in_memory().await.unwrap();
    async fn node(db: &Db, p: &Pipeline, name: &str, cfg: NodeConfig) -> Agent {
        let a = agent(db, name).await;
        db.set_agent_options(&a.id, &AgentOptions { node: Some(cfg), ..AgentOptions::default() }).await.unwrap();
        db.add_pipeline_agent(&p.id, &a.id).await.unwrap();
        a
    }
    let child = pipeline(&db, json!({})).await;
    node(&db, &child, "Enfant", NodeConfig::Transform { template: "enfant a reçu : {{tache}}".into() }).await;

    let parent = pipeline(&db, json!({})).await;
    let before = node(&db, &parent, "Avant", NodeConfig::Transform { template: "préparé {{tache}}".into() }).await;
    let call = node(&db, &parent, "Appel", NodeConfig::Pipeline { pipeline_id: child.id.clone(), input: String::new() }).await;
    let after = node(&db, &parent, "Après", NodeConfig::Transform { template: "fin : {{sortie}}".into() }).await;
    link(&db, &parent, &before, &call, EdgeKind::Delegation, 1).await;
    link(&db, &parent, &call, &after, EdgeKind::Delegation, 1).await;

    let looping = pipeline(&db, json!({})).await;
    node(&db, &looping, "Boucle", NodeConfig::Pipeline { pipeline_id: looping.id.clone(), input: "{{tache}}".into() }).await;

    let executor = LlmAgentExecutor {
        db: db.clone(),
        secrets: forge_core::secrets::SecretStore::new(),
        tools: forge_core::runtime::ToolRegistry::new(),
        tool_provider: None,
        skills_dir: None,
        auto_approve_skills: false,
        bus: None,
        human: None,
        personal: None,
    };
    let orch = Orchestrator::new(db.clone(), Arc::new(executor), MessageBus::default(), 1);
    let done = tokio::time::timeout(Duration::from_secs(10), orch.run_pipeline(&parent.id, "t", None, "X")).await.expect("pas de blocage sur la limite d'exécutions").unwrap();
    assert_eq!(done.status, TaskStatus::Succeeded, "{:?}", done.error);
    assert_eq!(result_text(&done.output.unwrap()), "fin : enfant a reçu : préparé X");
    // L'exécution enfant est une tâche à part, rattachée à sa parente, et la trace du nœud montre son lancement.
    let tasks = db.list_tasks(10).await.unwrap();
    let sub = tasks.iter().find(|t| t.pipeline_id.as_deref() == Some(child.id.as_str())).unwrap();
    assert_eq!((sub.status, sub.external_ref.clone()), (TaskStatus::Succeeded, Some(format!("parent:{}", done.id))));
    let kinds: Vec<String> = db.list_steps(&done.id).await.unwrap().into_iter().filter(|s| s.agent_id == call.id).map(|s| s.kind).collect();
    assert_eq!(kinds, ["input", "subpipeline", "final"]);

    let refused = orch.run_pipeline(&looping.id, "t", None, "X").await.unwrap();
    assert_eq!(refused.status, TaskStatus::Failed);
    assert!(refused.error.unwrap_or_default().contains("boucle de sous-pipelines"));
}

/// Client factice rendu par la jonction « abonnement personnel » : répond toujours la même chose.
struct Canned(&'static str);
#[async_trait]
impl forge_core::llm::LlmClient for Canned {
    async fn chat(&self, _req: forge_core::llm::ChatRequest) -> forge_core::CoreResult<forge_core::llm::ChatResponse> {
        Ok(forge_core::llm::ChatResponse { content: self.0.to_owned(), tool_calls: vec![] })
    }
}

struct Personal {
    answer: Result<&'static str, &'static str>,
    asked: Mutex<Vec<String>>,
}
#[async_trait]
impl PersonalLlm for Personal {
    async fn client(&self, task_id: &str) -> Result<Box<dyn forge_core::llm::LlmClient>, String> {
        self.asked.lock().unwrap().push(task_id.to_owned());
        self.answer.map(|a| Box::new(Canned(a)) as Box<dyn forge_core::llm::LlmClient>).map_err(str::to_owned)
    }
}

async fn run_one_agent(provider: LlmProvider, personal: Arc<Personal>) -> (Task, Arc<Personal>) {
    let db = Db::open_in_memory().await.unwrap();
    let p = pipeline(&db, json!({})).await;
    let mut a = agent(&db, "Solo").await;
    a.provider = provider;
    db.update_agent(&a).await.unwrap();
    db.add_pipeline_agent(&p.id, &a.id).await.unwrap();
    let executor = LlmAgentExecutor {
        db: db.clone(),
        secrets: forge_core::secrets::SecretStore::new(),
        tools: forge_core::runtime::ToolRegistry::new(),
        tool_provider: None,
        skills_dir: None,
        auto_approve_skills: false,
        bus: None,
        human: None,
        personal: Some(personal.clone()),
    };
    let orch = Orchestrator::new(db.clone(), Arc::new(executor), MessageBus::default(), 2);
    let task = orch.create_task(&p.id, "t", None, "Durand").await.unwrap();
    let _ = orch.execute_task(&task).await;
    (db.get_task(&task.id).await.unwrap(), personal)
}

#[tokio::test]
async fn a_subscription_agent_runs_on_the_client_the_personal_hook_gives() {
    let (done, personal) = run_one_agent(LlmProvider::ClaudeCode, Arc::new(Personal { answer: Ok("réponse personnelle"), asked: Mutex::default() })).await;
    assert_eq!(done.status, TaskStatus::Succeeded, "{:?}", done.error);
    assert!(done.output.unwrap().to_string().contains("réponse personnelle"));
    assert_eq!(personal.asked.lock().unwrap().as_slice(), [done.id], "la jonction reçoit l'identifiant de l'exécution");
}

#[tokio::test]
async fn a_refusal_of_the_personal_hook_reaches_the_run_unchanged_and_never_falls_back() {
    let (done, _) = run_one_agent(LlmProvider::ClaudeCode, Arc::new(Personal { answer: Err("Aucun abonnement disponible pour cette exécution"), asked: Mutex::default() })).await;
    assert_eq!(done.status, TaskStatus::Failed);
    assert!(done.error.unwrap_or_default().contains("Aucun abonnement disponible pour cette exécution"));
}

#[tokio::test]
async fn other_providers_never_ask_the_personal_hook() {
    let (_, personal) = run_one_agent(LlmProvider::Ollama, Arc::new(Personal { answer: Ok("x"), asked: Mutex::default() })).await;
    assert!(personal.asked.lock().unwrap().is_empty());
}
