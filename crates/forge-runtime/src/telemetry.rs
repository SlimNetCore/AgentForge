//! Observabilité : chaque exécution terminée est envoyée comme une trace OpenTelemetry (OTLP/HTTP, encodage JSON)
//! à un collecteur — Jaeger, Grafana Tempo, Honeycomb, Datadog, Langfuse… Une trace = une exécution ;
//! ses spans = les passages des agents et leurs appels d'outils, avec jetons et coût.
//!
//! L'export est fait à la main (un POST JSON) plutôt qu'avec le SDK OpenTelemetry : le format est simple et stable,
//! et cela évite une lourde chaîne de dépendances.

use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use forge_core::models::{Agent, AgentStep, Task, TaskStatus};
use forge_core::secrets::SecretStore;
use forge_db::Db;
use forge_orchestrator::{BusEvent, MessageBus};
use serde_json::{json, Value};
use tokio::sync::broadcast::error::RecvError;

/// Réglage : `{ enabled, endpoint, service_name, include_content }`.
pub const SETTING: &str = "telemetry";
/// Résultat du dernier envoi : `{ at, ok, message }`.
pub const STATUS: &str = "telemetry_status";
/// En-têtes d'authentification du collecteur (« Nom: valeur », un par ligne), gardés dans le trousseau.
pub const HEADERS_SECRET: &str = "telemetry:headers";

/// Longueur maximale d'un contenu (consigne, résultat, arguments) recopié dans un attribut.
const MAX_CONTENT: usize = 4000;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Adresse complète de dépôt des traces (`…/v1/traces`).
    pub endpoint: String,
    pub service_name: String,
    /// Recopier consignes, résultats et arguments d'outils dans les spans (désactivé par défaut : données sensibles).
    pub include_content: bool,
    pub headers: Vec<(String, String)>,
}

fn traces_url(endpoint: &str) -> String {
    let e = endpoint.trim().trim_end_matches('/');
    if e.ends_with("/v1/traces") { e.to_owned() } else { format!("{e}/v1/traces") }
}

/// En-têtes saisis dans l'application (« Nom: valeur » par ligne) ou au format OpenTelemetry (`nom=valeur,nom2=valeur2`).
fn parse_headers(text: &str) -> Vec<(String, String)> {
    let by_line = text.contains('\n') || text.contains(": ") || !text.contains('=');
    let parts: Vec<&str> = if by_line { text.lines().collect() } else { text.split(',').collect() };
    parts
        .into_iter()
        .filter_map(|l| l.split_once(if by_line { ':' } else { '=' }))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect()
}

/// Configuration active : le réglage de l'application, sinon les variables standard `OTEL_EXPORTER_OTLP_ENDPOINT`,
/// `OTEL_EXPORTER_OTLP_HEADERS` et `OTEL_SERVICE_NAME` (mode serveur). `None` = export désactivé.
pub async fn load(db: &Db, secrets: &SecretStore) -> Option<Config> {
    let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let cfg = db.get_setting(SETTING).await.ok().flatten().unwrap_or_default();
    let text = |k: &str| cfg.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let enabled = cfg.get("enabled").and_then(Value::as_bool);
    let endpoint = match enabled {
        Some(true) => text("endpoint")?,
        Some(false) => return None,
        None => env("OTEL_EXPORTER_OTLP_ENDPOINT")?,
    };
    let headers = match secrets.get(HEADERS_SECRET).await {
        Ok(h) => parse_headers(&h),
        Err(_) => env("OTEL_EXPORTER_OTLP_HEADERS").map(|h| parse_headers(&h)).unwrap_or_default(),
    };
    Some(Config {
        endpoint: traces_url(&endpoint),
        service_name: text("service_name").or_else(|| env("OTEL_SERVICE_NAME")).unwrap_or_else(|| "agentforge".into()),
        include_content: cfg.get("include_content").and_then(Value::as_bool).unwrap_or(false),
        headers,
    })
}

// ---------------------------------------------------------------- construction de la trace

fn fnv(seed: u64, text: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64 ^ seed;
    for b in text.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h.max(1)
}

/// Identifiant de trace (32 chiffres hexadécimaux) : celui de l'exécution quand c'est un UUID, sinon dérivé.
fn trace_id(task_id: &str) -> String {
    let hex: String = task_id.chars().filter(|c| *c != '-').collect();
    if hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit()) && hex.chars().any(|c| c != '0') {
        hex.to_ascii_lowercase()
    } else {
        format!("{:016x}{:016x}", fnv(1, task_id), fnv(2, task_id))
    }
}

fn span_id(key: &str) -> String {
    format!("{:016x}", fnv(0, key))
}

fn nanos(t: DateTime<Utc>) -> String {
    t.timestamp_nanos_opt().unwrap_or_default().max(0).to_string()
}

fn clip(text: &str) -> String {
    if text.chars().count() <= MAX_CONTENT { text.to_owned() } else { format!("{}…", text.chars().take(MAX_CONTENT).collect::<String>()) }
}

fn attr(key: &str, value: impl Into<Value>) -> Value {
    let value = match value.into() {
        Value::Bool(b) => json!({ "boolValue": b }),
        Value::Number(n) if n.is_i64() || n.is_u64() => json!({ "intValue": n.to_string() }),
        Value::Number(n) => json!({ "doubleValue": n }),
        Value::String(s) => json!({ "stringValue": s }),
        other => json!({ "stringValue": other.to_string() }),
    };
    json!({ "key": key, "value": value })
}

/// Un passage d'agent : de la réception de son entrée à sa dernière étape.
struct Run<'a> {
    agent_id: &'a str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    first_step: &'a str,
    steps: Vec<&'a AgentStep>,
    failed: Option<String>,
    input_tokens: i64,
    output_tokens: i64,
    cost_usd: f64,
}

fn runs(steps: &[AgentStep]) -> Vec<Run<'_>> {
    let mut ordered: Vec<&AgentStep> = steps.iter().collect();
    ordered.sort_by_key(|s| (s.created_at, s.seq));
    let mut out: Vec<Run> = Vec::new();
    let mut current: HashMap<&str, usize> = HashMap::new();
    for s in ordered {
        if s.kind == "usage" {
            // La consommation est enregistrée après la réponse : elle revient au dernier passage de l'agent.
            if let (Some(&i), Ok(u)) = (current.get(s.agent_id.as_str()), serde_json::from_str::<Value>(&s.content)) {
                out[i].input_tokens += u.get("input_tokens").and_then(Value::as_i64).unwrap_or(0);
                out[i].output_tokens += u.get("output_tokens").and_then(Value::as_i64).unwrap_or(0);
                out[i].cost_usd += u.get("cost_usd").and_then(Value::as_f64).unwrap_or(0.0);
            }
            continue;
        }
        let index = match current.get(s.agent_id.as_str()) {
            Some(&i) if s.kind != "input" => i,
            _ => {
                out.push(Run { agent_id: &s.agent_id, start: s.created_at, end: s.created_at, first_step: &s.id, steps: Vec::new(), failed: None, input_tokens: 0, output_tokens: 0, cost_usd: 0.0 });
                current.insert(&s.agent_id, out.len() - 1);
                out.len() - 1
            }
        };
        let run = &mut out[index];
        run.end = run.end.max(s.created_at);
        // Une erreur d'outil se rattrape souvent : seul un échec de la dernière étape fait échouer le passage.
        run.failed = (s.is_error && s.kind != "observation").then(|| clip(&s.content));
        run.steps.push(s);
    }
    out
}

/// Étapes qui deviennent des événements du span de l'agent (les appels d'outils ont leurs propres spans).
const EVENT_KINDS: [&str; 12] = ["decision", "delegation", "question", "answer", "retry", "fallback", "schema", "guard", "memory", "shared_memory", "compaction", "reflection"];

/// Trace OTLP (JSON) d'une exécution terminée.
pub fn build_trace(cfg: &Config, task: &Task, pipeline: Option<(&str, Option<i64>)>, agents: &HashMap<String, Agent>, nodes: &HashMap<String, String>, steps: &[AgentStep]) -> Value {
    let trace = trace_id(&task.id);
    let root = span_id(&task.id);
    let runs = runs(steps);
    let end = task.finished_at.or_else(|| runs.iter().map(|r| r.end).max()).unwrap_or(task.created_at).max(task.created_at);
    let (mut tokens_in, mut tokens_out, mut cost) = (0, 0, 0.0);
    let mut spans = Vec::new();

    for run in &runs {
        let agent = agents.get(run.agent_id);
        let name = agent.map_or("agent", |a| a.name.as_str());
        let node = nodes.get(run.agent_id);
        let id = span_id(run.first_step);
        let mut attrs = vec![attr("gen_ai.agent.id", run.agent_id), attr("gen_ai.agent.name", name)];
        match (node, agent) {
            (Some(kind), _) => attrs.extend([attr("agentforge.node.kind", kind.as_str())]),
            (None, Some(a)) => attrs.extend([attr("gen_ai.operation.name", "invoke_agent"), attr("gen_ai.provider.name", a.provider.as_str()), attr("gen_ai.request.model", a.model.as_str())]),
            (None, None) => {}
        }
        if run.input_tokens + run.output_tokens > 0 {
            attrs.extend([attr("gen_ai.usage.input_tokens", run.input_tokens), attr("gen_ai.usage.output_tokens", run.output_tokens)]);
            if run.cost_usd > 0.0 {
                attrs.push(attr("agentforge.cost_usd", run.cost_usd));
            }
        }
        tokens_in += run.input_tokens;
        tokens_out += run.output_tokens;
        cost += run.cost_usd;

        let mut events = Vec::new();
        let mut pending: Vec<&AgentStep> = Vec::new();
        for s in &run.steps {
            match s.kind.as_str() {
                "tool_call" => pending.push(s),
                "observation" => {
                    // Résultat d'un appel : il ferme le plus ancien appel en attente du même outil.
                    let Some(pos) = pending.iter().position(|c| c.name == s.name) else { continue };
                    let call = pending.remove(pos);
                    let tool = s.name.as_deref().unwrap_or("outil");
                    let mut a = vec![attr("gen_ai.operation.name", "execute_tool"), attr("gen_ai.tool.name", tool)];
                    if cfg.include_content {
                        a.extend([attr("gen_ai.tool.call.arguments", clip(&call.content)), attr("gen_ai.tool.call.result", clip(&s.content))]);
                    }
                    spans.push(json!({
                        "traceId": trace, "spanId": span_id(&call.id), "parentSpanId": id, "name": format!("execute_tool {tool}"), "kind": 1,
                        "startTimeUnixNano": nanos(call.created_at), "endTimeUnixNano": nanos(s.created_at.max(call.created_at)), "attributes": a,
                        "status": if s.is_error { json!({ "code": 2, "message": clip(&s.content) }) } else { json!({ "code": 1 }) },
                    }));
                }
                "input" if cfg.include_content => attrs.push(attr("agentforge.input", clip(&s.content))),
                "final" if cfg.include_content => attrs.push(attr("agentforge.output", clip(&s.content))),
                k if EVENT_KINDS.contains(&k) => {
                    let mut a = Vec::new();
                    if cfg.include_content {
                        a.push(attr("agentforge.content", clip(&s.content)));
                    }
                    if let Some(n) = &s.name {
                        a.push(attr("agentforge.name", n.as_str()));
                    }
                    events.push(json!({ "timeUnixNano": nanos(s.created_at), "name": k, "attributes": a }));
                }
                _ => {}
            }
        }
        spans.push(json!({
            "traceId": trace, "spanId": id, "parentSpanId": root,
            "name": if node.is_some() { format!("node {name}") } else { format!("invoke_agent {name}") },
            "kind": 1, "startTimeUnixNano": nanos(run.start), "endTimeUnixNano": nanos(run.end), "attributes": attrs, "events": events,
            "status": run.failed.as_ref().map_or_else(|| json!({ "code": 1 }), |m| json!({ "code": 2, "message": m })),
        }));
    }

    let status = task.status.as_str();
    let mut attrs = vec![attr("agentforge.task.id", task.id.as_str()), attr("agentforge.task.title", task.title.as_str()), attr("agentforge.task.status", status)];
    if let Some((name, version)) = pipeline {
        attrs.push(attr("agentforge.pipeline.name", name));
        if let Some(pid) = &task.pipeline_id {
            attrs.push(attr("agentforge.pipeline.id", pid.as_str()));
        }
        if let Some(v) = version {
            attrs.push(attr("agentforge.pipeline.version", v));
        }
    }
    if tokens_in + tokens_out > 0 {
        attrs.extend([attr("gen_ai.usage.input_tokens", tokens_in), attr("gen_ai.usage.output_tokens", tokens_out), attr("agentforge.cost_usd", cost)]);
    }
    if cfg.include_content {
        attrs.push(attr("agentforge.input", clip(&task.input.to_string())));
    }
    let failed = !matches!(task.status, TaskStatus::Succeeded);
    spans.push(json!({
        "traceId": trace, "spanId": root,
        "name": pipeline.map_or_else(|| format!("agent {}", task.title), |(n, _)| format!("pipeline {n}")),
        "kind": 2, "startTimeUnixNano": nanos(task.created_at), "endTimeUnixNano": nanos(end), "attributes": attrs,
        "status": if failed { json!({ "code": 2, "message": task.error.clone().unwrap_or_else(|| status.to_owned()) }) } else { json!({ "code": 1 }) },
    }));
    envelope(cfg, spans)
}

fn envelope(cfg: &Config, spans: Vec<Value>) -> Value {
    json!({ "resourceSpans": [{
        "resource": { "attributes": [attr("service.name", cfg.service_name.as_str()), attr("service.version", env!("CARGO_PKG_VERSION"))] },
        "scopeSpans": [{ "scope": { "name": "agentforge", "version": env!("CARGO_PKG_VERSION") }, "spans": spans }],
    }] })
}

// ---------------------------------------------------------------- envoi

/// Envoie la charge au collecteur ; l'erreur dit ce qu'il a répondu.
pub async fn send(cfg: &Config, payload: &Value) -> Result<String, String> {
    let client = reqwest::Client::builder().timeout(Duration::from_secs(15)).build().map_err(|e| e.to_string())?;
    let mut req = client.post(&cfg.endpoint).json(payload);
    for (k, v) in &cfg.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let res = req.send().await.map_err(|e| format!("collecteur injoignable ({}) : {e}", cfg.endpoint))?;
    let status = res.status();
    if status.is_success() {
        Ok(format!("{} a répondu {}", cfg.endpoint, status.as_u16()))
    } else {
        let body: String = res.text().await.unwrap_or_default().chars().take(300).collect();
        Err(format!("{} a répondu {} {body}", cfg.endpoint, status.as_u16()))
    }
}

async fn remember(db: &Db, result: &Result<String, String>) {
    let (ok, message) = match result {
        Ok(m) => (true, m.as_str()),
        Err(m) => (false, m.as_str()),
    };
    let _ = db.set_setting(STATUS, &json!({ "at": Utc::now().to_rfc3339(), "ok": ok, "message": message })).await;
}

/// Exporte une exécution terminée. Sans configuration active, ne fait rien.
pub async fn export_task(db: &Db, secrets: &SecretStore, task_id: &str) {
    let Some(cfg) = load(db, secrets).await else { return };
    let Ok(task) = db.get_task(task_id).await else { return };
    let steps = db.list_steps(task_id).await.unwrap_or_default();
    let mut agents = HashMap::new();
    let mut nodes = HashMap::new();
    for s in &steps {
        if agents.contains_key(&s.agent_id) {
            continue;
        }
        if let Ok(a) = db.get_agent(&s.agent_id).await {
            if let Some(kind) = db.agent_options(&a.id).await.ok().and_then(|o| o.node).and_then(|n| serde_json::to_value(n).ok()).and_then(|v| v.get("kind").and_then(Value::as_str).map(str::to_owned)) {
                nodes.insert(a.id.clone(), kind);
            }
            agents.insert(a.id.clone(), a);
        }
    }
    let name = match &task.pipeline_id {
        Some(pid) => db.get_pipeline(pid).await.ok().map(|p| p.name),
        None => None,
    };
    let version = db.task_version(task_id).await.ok().flatten().map(|v| v.number);
    let payload = build_trace(&cfg, &task, name.as_deref().map(|n| (n, version)), &agents, &nodes, &steps);
    let result = send(&cfg, &payload).await;
    if let Err(e) = &result {
        tracing::warn!(task = %task_id, error = %e, "telemetry export failed");
    }
    remember(db, &result).await;
}

/// Envoie un span d'essai pour vérifier l'adresse et les en-têtes.
pub async fn test(db: &Db, secrets: &SecretStore) -> Result<String, String> {
    let cfg = load(db, secrets).await.ok_or("activez l'export et renseignez l'adresse du collecteur")?;
    let now = Utc::now();
    let id = format!("essai-{}", now.timestamp_millis());
    let span = json!({
        "traceId": trace_id(&id), "spanId": span_id(&id), "name": "agentforge connection test", "kind": 1,
        "startTimeUnixNano": nanos(now - chrono::Duration::milliseconds(50)), "endTimeUnixNano": nanos(now),
        "attributes": [attr("agentforge.test", true)], "status": { "code": 1 },
    });
    let result = send(&cfg, &envelope(&cfg, vec![span])).await;
    remember(db, &result).await;
    result
}

/// Écoute la fin des exécutions et les exporte, sans jamais ralentir ni faire échouer un pipeline.
pub fn spawn(db: Db, secrets: SecretStore, bus: &MessageBus) {
    let mut rx = bus.subscribe();
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(BusEvent::TaskFinished { task_id, .. }) => {
                    let (db, secrets) = (db.clone(), secrets.clone());
                    tokio::spawn(async move {
                        // La consommation du dernier agent est enregistrée juste après la fin : on lui laisse le temps d'arriver.
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        export_task(&db, &secrets, &task_id).await;
                    });
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use forge_core::models::LlmProvider;

    #[allow(clippy::too_many_arguments)]
    fn step(id: &str, agent: &str, seq: i64, kind: &str, name: Option<&str>, content: &str, is_error: bool, at: i64) -> AgentStep {
        AgentStep { id: id.into(), task_id: "t".into(), agent_id: agent.into(), seq, kind: kind.into(), name: name.map(str::to_owned), content: content.into(), is_error, created_at: DateTime::from_timestamp(1_800_000_000 + at, 0).unwrap() }
    }

    fn sample(include_content: bool) -> Value {
        let cfg = Config { endpoint: "http://x/v1/traces".into(), service_name: "svc".into(), include_content, headers: vec![] };
        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let task: Task = serde_json::from_value(json!({
            "id": "3f2b8c1e-0a4d-4e9b-9c55-1d2e3f4a5b6c", "pipeline_id": "p1", "agent_id": null, "title": "Essai", "external_ref": null,
            "status": "failed", "input": "consigne secrète", "output": null, "error": "agent 'Dev' failed", "created_at": now, "finished_at": DateTime::from_timestamp(1_800_000_020, 0).unwrap(),
        }))
        .unwrap();
        let dev = Agent { version: 1, id: "a1".into(), name: "Dev".into(), role: "dev".into(), system_prompt: String::new(), provider: LlmProvider::Anthropic, model: "claude-sonnet-5-5".into(), temperature: 0.0, max_iterations: 5, pos_x: 0.0, pos_y: 0.0, created_at: now, updated_at: now };
        let agents = HashMap::from([("a1".to_owned(), dev)]);
        let steps = vec![
            step("s1", "a1", 0, "input", None, "consigne secrète", false, 1),
            step("s2", "a1", 1, "tool_call", Some("fs_read"), "{\"path\":\"a.rs\"}", false, 2),
            step("s3", "a1", 2, "observation", Some("fs_read"), "introuvable", true, 4),
            step("s4", "a1", 3, "retry", None, "nouvel essai", false, 5),
            step("s5", "a1", 4, "final", None, "échec", true, 9),
            step("s6", "a1", 100_000, "usage", None, "{\"input_tokens\":120,\"output_tokens\":30,\"cost_usd\":0.002}", false, 9),
        ];
        build_trace(&cfg, &task, Some(("Jira → MR", Some(4))), &agents, &HashMap::new(), &steps)
    }

    fn get<'a>(span: &'a Value, key: &str) -> Option<&'a Value> {
        span["attributes"].as_array().unwrap().iter().find(|a| a["key"] == key).map(|a| &a["value"])
    }

    #[test]
    fn a_run_becomes_a_trace_with_agent_and_tool_spans() {
        let trace = sample(false);
        let spans = trace["resourceSpans"][0]["scopeSpans"][0]["spans"].as_array().unwrap();
        assert_eq!(spans.len(), 3);
        let (tool, agent, root) = (&spans[0], &spans[1], &spans[2]);
        assert_eq!(root["traceId"], "3f2b8c1e0a4d4e9b9c551d2e3f4a5b6c");
        assert_eq!(root["name"], "pipeline Jira → MR");
        assert_eq!(root["status"]["code"], 2);
        assert_eq!(get(root, "agentforge.pipeline.version").unwrap()["intValue"], "4");
        assert_eq!(get(root, "gen_ai.usage.input_tokens").unwrap()["intValue"], "120");

        assert_eq!(agent["parentSpanId"], root["spanId"]);
        assert_eq!(agent["name"], "invoke_agent Dev");
        assert_eq!(get(agent, "gen_ai.request.model").unwrap()["stringValue"], "claude-sonnet-5-5");
        assert_eq!(get(agent, "gen_ai.usage.output_tokens").unwrap()["intValue"], "30");
        assert_eq!(agent["status"]["code"], 2);
        assert_eq!(agent["events"][0]["name"], "retry");
        assert_eq!(agent["endTimeUnixNano"], "1800000009000000000");

        assert_eq!(tool["parentSpanId"], agent["spanId"]);
        assert_eq!(tool["name"], "execute_tool fs_read");
        assert_eq!(tool["status"]["code"], 2);
        assert_eq!(tool["startTimeUnixNano"], "1800000002000000000");
    }

    #[test]
    fn content_leaves_the_machine_only_when_asked() {
        let quiet = sample(false).to_string();
        assert!(!quiet.contains("consigne secrète") && !quiet.contains("a.rs"));
        let full = sample(true).to_string();
        assert!(full.contains("consigne secrète") && full.contains("a.rs"));
    }

    #[test]
    fn endpoints_and_headers_are_normalized() {
        assert_eq!(traces_url("http://localhost:4318/"), "http://localhost:4318/v1/traces");
        assert_eq!(traces_url("https://api.honeycomb.io/v1/traces"), "https://api.honeycomb.io/v1/traces");
        assert_eq!(parse_headers("x-honeycomb-team: abc\nAuthorization: Basic eA=="), vec![("x-honeycomb-team".into(), "abc".into()), ("Authorization".into(), "Basic eA==".into())]);
        assert_eq!(parse_headers("api-key=abc,x-scope=dev"), vec![("api-key".into(), "abc".into()), ("x-scope".into(), "dev".into())]);
        assert_eq!(trace_id("pas-un-uuid").len(), 32);
    }

    /// Bout en bout : un pipeline s'exécute, et un collecteur local reçoit sa trace.
    #[tokio::test]
    async fn a_finished_run_reaches_the_collector() {
        use forge_core::models::{AgentOptions, NodeConfig, Pipeline};
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let collector = axum::Router::new().route(
            "/v1/traces",
            axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
                let tx = tx.clone();
                async move {
                    let _ = tx.send(body);
                    axum::Json(json!({}))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, collector).await.unwrap() });

        let dir = tempfile::tempdir().unwrap();
        let rt = crate::Runtime::init(dir.path()).await.unwrap();
        rt.db.set_setting(SETTING, &json!({ "enabled": true, "endpoint": endpoint, "service_name": "essai" })).await.unwrap();
        assert!(test(&rt.db, &rt.secrets).await.unwrap().ends_with("a répondu 200"));
        assert_eq!(rx.recv().await.unwrap()["resourceSpans"][0]["scopeSpans"][0]["spans"][0]["name"], "agentforge connection test");

        let now = Utc::now();
        let node = rt
            .db
            .create_agent(&Agent { version: 1,
                id: String::new(), name: "Gabarit".into(), role: "nœud".into(), system_prompt: String::new(), provider: LlmProvider::Ollama,
                model: "aucun".into(), temperature: 0.0, max_iterations: 1, pos_x: 0.0, pos_y: 0.0, created_at: now, updated_at: now,
            })
            .await
            .unwrap();
        rt.db.set_agent_options(&node.id, &AgentOptions { node: Some(NodeConfig::Transform { template: "ok".into() }), ..AgentOptions::default() }).await.unwrap();
        let p = rt.db.create_pipeline(&Pipeline { version: 1, id: String::new(), name: "Accusé".into(), description: String::new(), enabled: true, trigger: json!({}), created_at: now }).await.unwrap();
        rt.db.add_pipeline_agent(&p.id, &node.id).await.unwrap();
        let task = rt.orchestrator.create_task(&p.id, "Essai", None, "bonjour").await.unwrap();
        rt.orchestrator.execute_task(&task).await.unwrap();

        let trace = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.unwrap().unwrap();
        assert_eq!(trace["resourceSpans"][0]["resource"]["attributes"][0]["value"]["stringValue"], "essai");
        let spans = trace["resourceSpans"][0]["scopeSpans"][0]["spans"].as_array().unwrap();
        let names: Vec<&str> = spans.iter().map(|s| s["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["node Gabarit", "pipeline Accusé"]);
        assert_eq!(spans[1]["status"]["code"], 1);
        assert_eq!(get(&spans[0], "agentforge.node.kind").unwrap()["stringValue"], "transform");
        let status = rt.db.get_setting(STATUS).await.unwrap().unwrap();
        assert_eq!(status["ok"], true);
    }
}
