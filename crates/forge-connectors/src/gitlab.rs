//! Client GitLab (Merge Requests, API v4).

use async_trait::async_trait;
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{json, Value};

use crate::error::{ConnectorError, ConnectorResult};
use crate::forge::{GitForge, NewPullRequest, PullRequest, ReviewComment};
use crate::http::{encode_segment, send_json, str_field};

pub struct GitLabClient {
    http: Client,
    base_url: String,
    token: String,
    /// Identifiant numérique ou chemin `groupe/projet`.
    project: String,
}

impl GitLabClient {
    pub fn new(base_url: &str, token: &str, project: &str) -> Self {
        Self {
            http: Client::new(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            project: encode_segment(project),
        }
    }

    /// Vérifie le token et l'accès au projet ; renvoie son nom complet.
    pub async fn ping(&self) -> ConnectorResult<String> {
        let v = send_json(self.req(Method::GET, "")).await?;
        str_field(&v, "/name_with_namespace")
    }

    fn req(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}/api/v4/projects/{}{path}", self.base_url, self.project))
            .header("PRIVATE-TOKEN", &self.token)
    }
}

#[async_trait]
impl GitForge for GitLabClient {
    async fn list_files(&self, path: &str, reference: Option<&str>) -> ConnectorResult<Vec<String>> {
        let mut query: Vec<(&str, String)> = vec![("path", path.trim().trim_matches('/').to_owned()), ("per_page", "100".into())];
        if let Some(r) = reference.map(str::trim).filter(|r| !r.is_empty()) {
            query.push(("ref", r.to_owned()));
        }
        let v = send_json(self.req(Method::GET, "/repository/tree").query(&query)).await?;
        let mut out: Vec<String> = v
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| {
                        let name = e.get("name")?.as_str()?;
                        Some(if e.get("type").and_then(serde_json::Value::as_str) == Some("tree") { format!("{name}/") } else { name.to_owned() })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        Ok(out)
    }

    async fn read_file(&self, path: &str, reference: Option<&str>) -> ConnectorResult<String> {
        let file = encode_segment(path.trim().trim_matches('/'));
        let r = reference.map(str::trim).filter(|r| !r.is_empty()).unwrap_or("HEAD");
        crate::http::send_text(self.req(Method::GET, &format!("/repository/files/{file}/raw")).query(&[("ref", r)])).await
    }

    async fn create_pull_request(&self, pr: &NewPullRequest) -> ConnectorResult<PullRequest> {
        let rb = self.req(Method::POST, "/merge_requests").json(&json!({
            "source_branch": pr.source_branch,
            "target_branch": pr.target_branch,
            "title": pr.title,
            "description": pr.description,
        }));
        let v = send_json(rb).await?;
        Ok(PullRequest { id: str_field(&v, "/iid")?, url: str_field(&v, "/web_url")? })
    }

    async fn get_diff(&self, pr_id: &str) -> ConnectorResult<String> {
        let v = send_json(self.req(Method::GET, &format!("/merge_requests/{pr_id}/changes"))).await?;
        let changes = v.get("changes").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut out = String::new();
        for c in &changes {
            let old = c.get("old_path").and_then(Value::as_str).unwrap_or_default();
            let new = c.get("new_path").and_then(Value::as_str).unwrap_or_default();
            let diff = c.get("diff").and_then(Value::as_str).unwrap_or_default();
            out.push_str(&format!("--- a/{old}\n+++ b/{new}\n{diff}\n"));
        }
        Ok(out)
    }

    async fn post_comment(&self, pr_id: &str, body: &str) -> ConnectorResult<()> {
        let rb = self.req(Method::POST, &format!("/merge_requests/{pr_id}/notes")).json(&json!({"body": body}));
        send_json(rb).await?;
        Ok(())
    }

    async fn post_line_comment(&self, pr_id: &str, path: &str, line: u32, body: &str) -> ConnectorResult<()> {
        // GitLab exige les SHA de la dernière version du diff pour ancrer le commentaire.
        let versions = send_json(self.req(Method::GET, &format!("/merge_requests/{pr_id}/versions"))).await?;
        let latest = versions
            .as_array()
            .and_then(|a| a.first())
            .ok_or_else(|| ConnectorError::BadResponse("merge request has no versions".into()))?;
        let rb = self.req(Method::POST, &format!("/merge_requests/{pr_id}/discussions")).json(&json!({
            "body": body,
            "position": {
                "position_type": "text",
                "base_sha": str_field(latest, "/base_commit_sha")?,
                "start_sha": str_field(latest, "/start_commit_sha")?,
                "head_sha": str_field(latest, "/head_commit_sha")?,
                "new_path": path,
                "new_line": line,
            }
        }));
        send_json(rb).await?;
        Ok(())
    }

    async fn list_comments(&self, pr_id: &str) -> ConnectorResult<Vec<ReviewComment>> {
        let v = send_json(self.req(Method::GET, &format!("/merge_requests/{pr_id}/discussions"))).await?;
        let mut out = Vec::new();
        for d in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            for n in d.get("notes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
                if n.get("system").and_then(Value::as_bool).unwrap_or(false) {
                    continue;
                }
                out.push(ReviewComment {
                    author: str_field(n, "/author/username").unwrap_or_default(),
                    body: str_field(n, "/body").unwrap_or_default(),
                    path: n.pointer("/position/new_path").and_then(Value::as_str).map(str::to_owned),
                    line: n.pointer("/position/new_line").and_then(Value::as_u64).and_then(|l| u32::try_from(l).ok()),
                });
            }
        }
        Ok(out)
    }
}
