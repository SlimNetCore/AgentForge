//! Client MCP (Model Context Protocol) minimal, transport stdio : les outils d'un serveur MCP
//! deviennent des outils d'agent sans écrire de connecteur.
//!
//! Protocole : JSON-RPC 2.0, un message JSON par ligne sur stdin/stdout du processus serveur.
//! Séquence : `initialize` -> notification `notifications/initialized` -> `tools/list` -> `tools/call`.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use forge_core::runtime::ToolRegistry;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::tools::raw_tool;

const PROTOCOL_VERSION: &str = "2025-06-18";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);
const CALL_TIMEOUT: Duration = Duration::from_secs(300);

/// Serveur MCP configuré par l'utilisateur (réglage `mcp_servers`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

struct Io {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    // Gardé pour que le processus soit tué quand le client est abandonné (`kill_on_drop`).
    _child: Child,
}

pub struct McpClient {
    io: Mutex<Io>,
    dead: AtomicBool,
}

impl McpClient {
    /// Lance le serveur et effectue la poignée de main MCP.
    pub async fn connect(cfg: &McpServerConfig) -> Result<Arc<Self>, String> {
        if cfg.command.trim().is_empty() {
            return Err("commande vide".into());
        }
        // Sous Windows, `npx`, `uvx`… sont des scripts .cmd : ils doivent passer par l'interpréteur.
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(&cfg.command);
            c
        } else {
            Command::new(&cfg.command)
        };
        cmd.args(&cfg.args).envs(&cfg.env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        {
            // Pas de fenêtre de console qui clignote.
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().map_err(|e| format!("impossible de lancer « {} » : {e}", cfg.command))?;
        let stdin = child.stdin.take().ok_or("stdin du serveur indisponible")?;
        let stdout = child.stdout.take().ok_or("stdout du serveur indisponible")?;
        let client = Arc::new(Self { io: Mutex::new(Io { stdin, stdout: BufReader::new(stdout), next_id: 1, _child: child }), dead: AtomicBool::new(false) });

        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "AgentForge", "version": env!("CARGO_PKG_VERSION")}
        });
        client.request("initialize", init, CONNECT_TIMEOUT).await?;
        client.notify("notifications/initialized").await?;
        Ok(client)
    }

    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    async fn notify(&self, method: &str) -> Result<(), String> {
        let mut io = self.io.lock().await;
        let line = format!("{}\n", json!({"jsonrpc": "2.0", "method": method}));
        io.stdin.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
        io.stdin.flush().await.map_err(|e| e.to_string())
    }

    /// Envoie une requête et attend sa réponse ; les notifications du serveur sont ignorées et ses
    /// requêtes (ex. `roots/list`) reçoivent « méthode non gérée ».
    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let mut io = self.io.lock().await;
        let id = io.next_id;
        io.next_id += 1;
        let exchange = async {
            let line = format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
            io.stdin.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
            io.stdin.flush().await.map_err(|e| e.to_string())?;
            loop {
                let mut buf = String::new();
                let n = io.stdout.read_line(&mut buf).await.map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("le serveur MCP s'est arrêté".to_owned());
                }
                let Ok(msg) = serde_json::from_str::<Value>(buf.trim()) else { continue };
                if msg.get("id").and_then(Value::as_u64) == Some(id) && msg.get("method").is_none() {
                    if let Some(err) = msg.get("error") {
                        return Err(err.get("message").and_then(Value::as_str).unwrap_or("erreur MCP").to_owned());
                    }
                    return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
                }
                // Requête du serveur vers le client : on répond qu'elle n'est pas prise en charge.
                if let (Some(req_id), Some(_)) = (msg.get("id"), msg.get("method")) {
                    let reply = format!("{}\n", json!({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": "method not supported"}}));
                    io.stdin.write_all(reply.as_bytes()).await.map_err(|e| e.to_string())?;
                    io.stdin.flush().await.map_err(|e| e.to_string())?;
                }
            }
        };
        let result = match tokio::time::timeout(timeout, exchange).await {
            Ok(r) => r,
            Err(_) => Err(format!("délai dépassé ({} s) pour {method}", timeout.as_secs())),
        };
        if result.as_ref().is_err_and(|e| e.contains("arrêté") || e.contains("délai dépassé") || e.contains("pipe")) {
            // Flux désynchronisé ou processus mort : le client ne doit plus être réutilisé.
            self.dead.store(true, Ordering::SeqCst);
        }
        result
    }

    pub async fn list_tools(&self) -> Result<Vec<McpTool>, String> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..50 {
            let params = cursor.as_ref().map_or_else(|| json!({}), |c| json!({"cursor": c}));
            let res = self.request("tools/list", params, CONNECT_TIMEOUT).await?;
            for t in res.get("tools").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
                let Some(name) = t.get("name").and_then(Value::as_str) else { continue };
                tools.push(McpTool {
                    name: name.to_owned(),
                    description: t.get("description").and_then(Value::as_str).unwrap_or_default().to_owned(),
                    input_schema: t.get("inputSchema").cloned().unwrap_or_else(|| json!({"type": "object"})),
                });
            }
            cursor = res.get("nextCursor").and_then(Value::as_str).map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        Ok(tools)
    }

    /// Appelle un outil ; le texte des blocs `text` est renvoyé (les autres types sont signalés).
    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<String, String> {
        let res = self.request("tools/call", json!({"name": name, "arguments": arguments}), CALL_TIMEOUT).await?;
        let mut out = String::new();
        for block in res.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => out.push_str(block.get("text").and_then(Value::as_str).unwrap_or_default()),
                Some(other) => out.push_str(&format!("[contenu {other} non affiché]")),
                None => {}
            }
            out.push('\n');
        }
        if out.trim().is_empty()
            && let Some(s) = res.get("structuredContent") {
                out = s.to_string();
            }
        if res.get("isError").and_then(Value::as_bool).unwrap_or(false) {
            return Err(out.trim().to_owned());
        }
        Ok(out.trim().to_owned())
    }
}

/// Nom d'outil exposé aux modèles : `mcp__serveur__outil`, limité à `[A-Za-z0-9_-]{1,64}`.
pub fn exposed_name(server: &str, tool: &str) -> String {
    let clean = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect::<String>();
    format!("mcp__{}__{}", clean(server), clean(tool)).chars().take(64).collect()
}

struct Connected {
    config: McpServerConfig,
    client: Arc<McpClient>,
    tools: Vec<McpTool>,
}

/// Garde les serveurs MCP connectés d'une exécution d'agent à l'autre (un processus par serveur).
#[derive(Default)]
pub struct McpManager {
    servers: Mutex<HashMap<String, Connected>>,
}

impl McpManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Connecte (ou réutilise) chaque serveur et enregistre ses outils. Renvoie, par serveur,
    /// le nombre d'outils ou l'erreur de connexion.
    pub async fn register(&self, configs: &[McpServerConfig], reg: &mut ToolRegistry) -> Vec<(String, Result<usize, String>)> {
        self.register_only(configs, None, reg).await
    }

    /// Comme [`Self::register`], mais limité aux serveurs nommés dans `allowed` (choix propre à un agent).
    /// Les autres serveurs configurés restent connectés pour les agents qui les utilisent ; un serveur
    /// n'est lancé que lorsqu'un agent en a besoin.
    pub async fn register_only(&self, configs: &[McpServerConfig], allowed: Option<&[String]>, reg: &mut ToolRegistry) -> Vec<(String, Result<usize, String>)> {
        let mut servers = self.servers.lock().await;
        // Les serveurs retirés de la configuration sont arrêtés.
        servers.retain(|name, _| configs.iter().any(|c| &c.name == name));
        let mut report = Vec::new();
        for cfg in configs {
            if allowed.is_some_and(|a| !a.contains(&cfg.name)) {
                continue;
            }
            let reusable = servers.get(&cfg.name).is_some_and(|s| &s.config == cfg && !s.client.is_dead());
            if !reusable {
                servers.remove(&cfg.name);
                let connected = async {
                    let client = McpClient::connect(cfg).await?;
                    let tools = client.list_tools().await?;
                    Ok::<_, String>(Connected { config: cfg.clone(), client, tools })
                }
                .await;
                match connected {
                    Ok(c) => {
                        servers.insert(cfg.name.clone(), c);
                    }
                    Err(e) => {
                        tracing::warn!(server = %cfg.name, error = %e, "MCP server unavailable");
                        report.push((cfg.name.clone(), Err(e)));
                        continue;
                    }
                }
            }
            let Some(server) = servers.get(&cfg.name) else { continue };
            for t in &server.tools {
                let (client, tool_name) = (server.client.clone(), t.name.clone());
                reg.register(raw_tool(
                    &exposed_name(&cfg.name, &t.name),
                    &format!("[MCP {}] {}", cfg.name, t.description),
                    t.input_schema.clone(),
                    move |args| {
                        let (client, tool_name) = (client.clone(), tool_name.clone());
                        async move { client.call_tool(&tool_name, args).await }
                    },
                ));
            }
            report.push((cfg.name.clone(), Ok(server.tools.len())));
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = r#"
import sys, json
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    method, rid = m["method"], m["id"]
    if method == "initialize":
        res = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}}
    elif method == "tools/list":
        res = {"tools": [{"name": "echo.upper", "description": "Majuscules", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}}]}
    elif method == "tools/call":
        res = {"content": [{"type": "text", "text": m["params"]["arguments"]["text"].upper()}]}
    else:
        res = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": rid, "result": res}) + "\n")
    sys.stdout.flush()
"#;

    #[tokio::test]
    async fn stdio_server_tools_are_listed_and_callable() {
        let python = if cfg!(windows) { "python" } else { "python3" };
        if std::process::Command::new(python).arg("--version").output().is_err() {
            return; // pas d'interpréteur pour le faux serveur
        }
        let dir = std::env::temp_dir().join(format!("forge-mcp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("server.py");
        let _ = std::fs::write(&script, SERVER);
        let cfg = McpServerConfig { name: "démo".into(), command: python.into(), args: vec![script.display().to_string()], env: HashMap::new() };

        let manager = McpManager::new();
        let mut reg = ToolRegistry::new();
        let report = manager.register(std::slice::from_ref(&cfg), &mut reg).await;
        assert_eq!(report, vec![("démo".to_owned(), Ok(1))]);
        let name = exposed_name("démo", "echo.upper");
        assert_eq!(name, "mcp__d_mo__echo_upper");
        let tool = reg.get(&name).cloned();
        let out = match tool {
            Some(t) => t.call(json!({"text": "bonjour"})).await,
            None => Err("outil absent".into()),
        };
        assert_eq!(out, Ok("BONJOUR".to_owned()));

        // Même configuration : le processus est réutilisé (pas d'erreur, même nombre d'outils).
        let mut reg2 = ToolRegistry::new();
        assert_eq!(manager.register(std::slice::from_ref(&cfg), &mut reg2).await, vec![("démo".to_owned(), Ok(1))]);

        // Un agent qui n'a pas choisi ce serveur n'en reçoit pas les outils ; celui qui l'a choisi, si.
        let mut none = ToolRegistry::new();
        assert!(manager.register_only(std::slice::from_ref(&cfg), Some(&[]), &mut none).await.is_empty());
        assert!(none.specs().is_empty());
        let mut some = ToolRegistry::new();
        manager.register_only(std::slice::from_ref(&cfg), Some(&["démo".to_owned()]), &mut some).await;
        assert_eq!(some.specs().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn unknown_command_reports_an_error() {
        let cfg = McpServerConfig { name: "x".into(), command: "commande-inexistante-forge".into(), args: vec![], env: HashMap::new() };
        let mut reg = ToolRegistry::new();
        let report = McpManager::new().register(&[cfg], &mut reg).await;
        assert!(report[0].1.is_err());
        assert!(reg.specs().is_empty());
    }
}
