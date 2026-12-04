//! Client GitHub (Pull Requests, REST API).

use async_trait::async_trait;
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{json, Value};

use crate::error::ConnectorResult;
use crate::forge::{GitForge, NewPullRequest, PullRequest, ReviewComment};
use crate::http::{encode_segment, send_json, send_text, str_field};

pub struct GitHubClient {
    http: Client,
    base_url: String,
    token: String,
    owner: String,
    repo: String,
}

impl GitHubClient {
    /// `base_url` : `https://api.github.com` (ou une instance GitHub Enterprise).
    pub fn new(base_url: &str, token: &str, owner: &str, repo: &str) -> Self {
        Self {
            http: Client::new(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            owner: owner.to_owned(),
            repo: repo.to_owned(),
        }
    }

    fn req(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}/repos/{}/{}{path}", self.base_url, self.owner, self.repo))
            .bearer_auth(&self.token)
            .header("User-Agent", "agentforge")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("Accept", "application/vnd.github+json")
    }
}

impl GitHubClient {
    /// Vérifie le jeton et l'accès au dépôt ; renvoie son nom complet.
    pub async fn ping(&self) -> ConnectorResult<String> {
        let v = send_json(self.req(Method::GET, "")).await?;
        str_field(&v, "/full_name")
    }

    fn contents(&self, path: &str, reference: Option<&str>) -> RequestBuilder {
        let clean = path.trim().trim_matches('/').split('/').filter(|s| !s.is_empty()).map(encode_segment).collect::<Vec<_>>().join("/");
        let rb = self.req(Method::GET, &format!("/contents/{clean}"));
        match reference.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => rb.query(&[("ref", r)]),
            None => rb,
        }
    }
}

#[async_trait]
impl GitForge for GitHubClient {
    async fn list_files(&self, path: &str, reference: Option<&str>) -> ConnectorResult<Vec<String>> {
        let v = send_json(self.contents(path, reference)).await?;
        let entries = v.as_array().ok_or_else(|| crate::error::ConnectorError::BadResponse("ce chemin est un fichier, pas un dossier".into()))?;
        let mut out: Vec<String> = entries
            .iter()
            .filter_map(|e| {
                let name = e.get("name")?.as_str()?;
                Some(if e.get("type").and_then(Value::as_str) == Some("dir") { format!("{name}/") } else { name.to_owned() })
            })
            .collect();
        out.sort();
        Ok(out)
    }

    async fn read_file(&self, path: &str, reference: Option<&str>) -> ConnectorResult<String> {
        send_text(self.contents(path, reference).header("Accept", "application/vnd.github.raw")).await
    }

    async fn create_pull_request(&self, pr: &NewPullRequest) -> ConnectorResult<PullRequest> {
        let rb = self.req(Method::POST, "/pulls").json(&json!({
            "title": pr.title, "body": pr.description, "head": pr.source_branch, "base": pr.target_branch,
        }));
        let v = send_json(rb).await?;
        Ok(PullRequest { id: str_field(&v, "/number")?, url: str_field(&v, "/html_url")? })
    }

    async fn get_diff(&self, pr_id: &str) -> ConnectorResult<String> {
        send_text(self.req(Method::GET, &format!("/pulls/{pr_id}")).header("Accept", "application/vnd.github.diff"))
            .await
    }

    async fn post_comment(&self, pr_id: &str, body: &str) -> ConnectorResult<()> {
        send_json(self.req(Method::POST, &format!("/issues/{pr_id}/comments")).json(&json!({"body": body}))).await?;
        Ok(())
    }

    async fn post_line_comment(&self, pr_id: &str, path: &str, line: u32, body: &str) -> ConnectorResult<()> {
        let pr = send_json(self.req(Method::GET, &format!("/pulls/{pr_id}"))).await?;
        let rb = self.req(Method::POST, &format!("/pulls/{pr_id}/comments")).json(&json!({
            "body": body,
            "commit_id": str_field(&pr, "/head/sha")?,
            "path": path,
            "line": line,
            "side": "RIGHT",
        }));
        send_json(rb).await?;
        Ok(())
    }

    async fn list_comments(&self, pr_id: &str) -> ConnectorResult<Vec<ReviewComment>> {
        let mut out = Vec::new();
        let inline = send_json(self.req(Method::GET, &format!("/pulls/{pr_id}/comments"))).await?;
        let general = send_json(self.req(Method::GET, &format!("/issues/{pr_id}/comments"))).await?;
        for c in inline.as_array().into_iter().chain(general.as_array()).flatten() {
            out.push(ReviewComment {
                author: str_field(c, "/user/login").unwrap_or_default(),
                body: str_field(c, "/body").unwrap_or_default(),
                path: c.get("path").and_then(Value::as_str).map(str::to_owned),
                line: c.get("line").and_then(Value::as_u64).and_then(|l| u32::try_from(l).ok()),
            });
        }
        Ok(out)
    }
}
