#![allow(clippy::unwrap_used, clippy::expect_used)]

use async_trait::async_trait;
use chrono::Utc;
use forge_core::llm::{ChatRequest, ChatResponse, LlmClient};
use forge_core::models::{Agent, LlmProvider, SkillStatus};
use forge_core::runtime::{AgentEvent, RunOutcome};
use forge_core::CoreResult;
use forge_db::Db;
use forge_skills::SkillLearner;

struct Fixed(&'static str);
#[async_trait]
impl LlmClient for Fixed {
    async fn chat(&self, _: ChatRequest) -> CoreResult<ChatResponse> {
        Ok(ChatResponse { content: self.0.into(), tool_calls: vec![] })
    }
}

fn outcome(tool_calls: usize, completed: bool) -> RunOutcome {
    let trace = (0..tool_calls)
        .map(|_| AgentEvent::ToolCall { name: "git".into(), arguments: serde_json::json!({}) })
        .collect();
    RunOutcome { final_answer: "ok".into(), trace, iterations: tool_calls, completed }
}

#[tokio::test]
async fn distills_and_persists_pending_skill() {
    let llm = Fixed(r#"{"reusable": true, "name": "Revue Diff", "description": "d",
        "allowed_tools": ["git"], "instructions": "1. lire le diff"}"#);
    let learner = SkillLearner { llm: &llm, model: "m".into() };
    let m = learner.distill("t", &outcome(3, true)).await.unwrap().unwrap();
    assert_eq!(m.name, "learned_skill_revue_diff");

    let db = Db::open_in_memory().await.unwrap();
    let agent = db
        .create_agent(&Agent { version: 1,
            id: String::new(), name: "a".into(), role: "r".into(), system_prompt: String::new(),
            provider: LlmProvider::Ollama, model: "m".into(), temperature: 0.0, max_iterations: 5,
            pos_x: 0.0, pos_y: 0.0, created_at: Utc::now(), updated_at: Utc::now(),
        })
        .await
        .unwrap();
    let dir = std::env::temp_dir().join("forge-skills-test");
    let s = SkillLearner::persist(&db, &agent.id, &m, false, Some(&dir)).await.unwrap();
    assert_eq!(s.status, SkillStatus::Pending);
    assert!(dir.join("learned_skill_revue_diff.md").exists());
    // Non approuvé : pas injecté.
    assert!(db.skills_for_agent(&agent.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn skips_simple_or_failed_runs() {
    let llm = Fixed(r#"{"reusable": true, "name": "x", "instructions": "i"}"#);
    let learner = SkillLearner { llm: &llm, model: "m".into() };
    assert!(learner.distill("t", &outcome(1, true)).await.unwrap().is_none());
    assert!(learner.distill("t", &outcome(5, false)).await.unwrap().is_none());
}
