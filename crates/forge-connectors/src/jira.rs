//! Client Jira Cloud (REST API v2 : descriptions et commentaires en texte brut).

use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};

use crate::error::{ConnectorError, ConnectorResult};
use crate::http::{send_json, str_field};
use crate::tracker::{Issue, IssueTracker};

pub struct JiraClient {
    http: Client,
    base_url: String,
    email: String,
    api_token: String,
}

impl JiraClient {
    pub fn new(base_url: &str, email: &str, api_token: &str) -> Self {
        Self {
            http: Client::new(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            email: email.to_owned(),
            api_token: api_token.to_owned(),
        }
    }

    /// Vérifie les identifiants ; renvoie le nom de l'utilisateur authentifié.
    pub async fn ping(&self) -> ConnectorResult<String> {
        let v = send_json(self.req(reqwest::Method::GET, "/myself")).await?;
        str_field(&v, "/displayName")
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}/rest/api/2{path}", self.base_url))
            .basic_auth(&self.email, Some(&self.api_token))
    }
}

fn parse_issue(v: &Value) -> ConnectorResult<Issue> {
    Ok(Issue {
        key: str_field(v, "/key")?,
        summary: str_field(v, "/fields/summary").unwrap_or_default(),
        description: v.pointer("/fields/description").and_then(Value::as_str).unwrap_or_default().to_owned(),
        status: str_field(v, "/fields/status/name").unwrap_or_default(),
        issue_type: str_field(v, "/fields/issuetype/name").unwrap_or_default(),
    })
}

#[async_trait]
impl IssueTracker for JiraClient {
    async fn get_issue(&self, key: &str) -> ConnectorResult<Issue> {
        let v = send_json(self.req(reqwest::Method::GET, &format!("/issue/{key}"))).await?;
        parse_issue(&v)
    }

    async fn search(&self, query: &str, max_results: u32) -> ConnectorResult<Vec<Issue>> {
        let rb = self.req(reqwest::Method::GET, "/search/jql").query(&[
            ("jql", query),
            ("maxResults", &max_results.to_string()),
            ("fields", "summary,description,status,issuetype"),
        ]);
        let v = send_json(rb).await?;
        v.get("issues")
            .and_then(Value::as_array)
            .ok_or_else(|| ConnectorError::BadResponse("missing issues".into()))?
            .iter()
            .map(parse_issue)
            .collect()
    }

    async fn transition(&self, key: &str, status: &str) -> ConnectorResult<()> {
        let v = send_json(self.req(reqwest::Method::GET, &format!("/issue/{key}/transitions"))).await?;
        let transitions = v.get("transitions").and_then(Value::as_array).cloned().unwrap_or_default();
        let id = transitions
            .iter()
            .find(|t| {
                let name = t.get("name").and_then(Value::as_str).unwrap_or_default();
                let to = t.pointer("/to/name").and_then(Value::as_str).unwrap_or_default();
                name.eq_ignore_ascii_case(status) || to.eq_ignore_ascii_case(status)
            })
            .and_then(|t| t.get("id").and_then(Value::as_str))
            .ok_or_else(|| ConnectorError::BadResponse(format!("no transition named '{status}' for {key}")))?;
        let rb = self
            .req(reqwest::Method::POST, &format!("/issue/{key}/transitions"))
            .json(&json!({"transition": {"id": id}}));
        send_json(rb).await?;
        Ok(())
    }

    async fn add_comment(&self, key: &str, body: &str) -> ConnectorResult<()> {
        let rb = self.req(reqwest::Method::POST, &format!("/issue/{key}/comment")).json(&json!({"body": body}));
        send_json(rb).await?;
        Ok(())
    }

    async fn create_subtask(&self, parent_key: &str, summary: &str, description: &str) -> ConnectorResult<Issue> {
        let project = parent_key
            .rsplit_once('-')
            .map(|(p, _)| p)
            .ok_or_else(|| ConnectorError::BadResponse(format!("invalid issue key '{parent_key}'")))?;
        let rb = self.req(reqwest::Method::POST, "/issue").json(&json!({"fields": {
            "project": {"key": project},
            "parent": {"key": parent_key},
            "summary": summary,
            "description": description,
            "issuetype": {"name": "Sub-task"},
        }}));
        let created = send_json(rb).await?;
        self.get_issue(&str_field(&created, "/key")?).await
    }
}
