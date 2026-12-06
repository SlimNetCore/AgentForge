//! Fournisseur « Claude Code (abonnement) » : chaque appel passe par le CLI `claude` installé et connecté sur la
//! machine, donc par l'abonnement (Pro / Max) au lieu du crédit API. Le CLI ne sert que de moteur de texte : ses
//! propres outils sont désactivés. Les outils d'AgentForge sont décrits dans le prompt et le modèle les appelle
//! par un bloc `<tool_calls>[…]</tool_calls>`, que l'on convertit en vrais appels.

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

use super::{ChatMessage, ChatRequest, ChatResponse, LlmClient, Role, ToolCall, ToolSpec};
use crate::error::{CoreError, CoreResult};

/// Durée maximale d'un appel au CLI.
const CALL_TIMEOUT_SECS: u64 = 900;

pub struct ClaudeCodeClient {
    usage: super::UsageCounter,
}

impl ClaudeCodeClient {
    pub fn new() -> Self {
        Self { usage: Default::default() }
    }
}

impl Default for ClaudeCodeClient {
    fn default() -> Self {
        Self::new()
    }
}

fn tools_section(tools: &[ToolSpec]) -> String {
    let mut out = String::from(
        "\n\n# Outils disponibles\nTu peux appeler des outils. Pour en appeler un ou plusieurs, termine ta réponse par un bloc EXACTEMENT de cette forme \
         (JSON valide, rien après le bloc) :\n<tool_calls>[{\"name\": \"nom_outil\", \"arguments\": {\"param\": \"valeur\"}}]</tool_calls>\n\
         Tu recevras les résultats au tour suivant. Sans bloc <tool_calls>, ta réponse est considérée comme finale. N'utilise QUE les outils ci-dessous.\n",
    );
    for t in tools {
        out.push_str(&format!("\n## {}\n{}\nParamètres (schéma JSON) : {}\n", t.name, t.description, t.parameters));
    }
    out
}

/// Conversation aplatie en texte : le CLI prend un seul prompt.
fn build_prompt(messages: &[ChatMessage]) -> (String, String) {
    let mut system = String::new();
    let mut body = String::new();
    for m in messages {
        match m.role {
            Role::System => {
                system.push_str(&m.content);
                system.push('\n');
            }
            Role::User => body.push_str(&format!("[Utilisateur]\n{}\n\n", m.content)),
            Role::Assistant => {
                body.push_str(&format!("[Assistant]\n{}\n", m.content));
                if !m.tool_calls.is_empty() {
                    let calls: Vec<Value> = m.tool_calls.iter().map(|c| json!({"id": c.id, "name": c.name, "arguments": c.arguments})).collect();
                    body.push_str(&format!("<tool_calls>{}</tool_calls>\n", Value::Array(calls)));
                }
                body.push('\n');
            }
            Role::Tool => body.push_str(&format!("[Résultat d'outil {}]\n{}\n\n", m.tool_call_id.as_deref().unwrap_or("?"), m.content)),
        }
    }
    body.push_str("[Assistant]\n");
    (system, body)
}

/// Sépare le texte et les appels d'outils d'une réponse.
fn parse_reply(text: &str) -> (String, Vec<ToolCall>) {
    let (Some(start), Some(end)) = (text.rfind("<tool_calls>"), text.rfind("</tool_calls>")) else { return (text.trim().to_owned(), vec![]) };
    if end < start {
        return (text.trim().to_owned(), vec![]);
    }
    let json_part = &text[start + "<tool_calls>".len()..end];
    let calls = serde_json::from_str::<Value>(json_part.trim())
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            Some(ToolCall {
                id: format!("cc_{}_{i}", uuid_like()),
                name: c.get("name")?.as_str()?.to_owned(),
                arguments: c.get("arguments").cloned().unwrap_or_else(|| json!({})),
            })
        })
        .collect::<Vec<_>>();
    if calls.is_empty() {
        return (text.trim().to_owned(), vec![]);
    }
    (text[..start].trim().to_owned(), calls)
}

fn uuid_like() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{:x}{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()), N.fetch_add(1, Ordering::Relaxed))
}

#[async_trait]
impl LlmClient for ClaudeCodeClient {
    async fn chat(&self, req: ChatRequest) -> CoreResult<ChatResponse> {
        crate::policy::check_personal_providers().map_err(crate::error::CoreError::Llm)?;
        let (mut system, prompt) = build_prompt(&req.messages);
        if !req.tools.is_empty() {
            system.push_str(&tools_section(&req.tools));
        }
        let dir = std::env::temp_dir().join("agentforge-claude-code");
        let _ = tokio::fs::create_dir_all(&dir).await;
        let mut cmd = tokio::process::Command::new("claude");
        cmd.args(["-p", "--output-format", "json", "--no-session-persistence", "--tools", "", "--disable-slash-commands"])
            // Ignore les serveurs MCP de la config du CLI (ex. IDE) : leurs outils sont refusés en mode non
            // interactif ; les outils de la plateforme passent par le protocole texte.
            .arg("--strict-mcp-config")
            .args(["--model", &req.model])
            // Le vrai prompt système (long : outils, consignes) passe par l'entrée standard : en argument,
            // il dépasserait la limite de ligne de commande de Windows (erreur 206).
            .arg("--system-prompt")
            .arg("Tu es un assistant. Les instructions système complètes figurent au début du message : applique-les à la lettre.")
            .current_dir(&dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            // Une clé API dans l'environnement ferait facturer l'API au lieu de l'abonnement.
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("ANTHROPIC_AUTH_TOKEN");
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // pas de fenêtre console
        let mut child = cmd.spawn().map_err(|e| {
            CoreError::Llm(format!("impossible de lancer le CLI `claude` ({e}). Installez Claude Code et connectez-vous avec votre abonnement (`claude` puis /login)."))
        })?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(format!("# Instructions système
{system}

# Conversation
{prompt}").as_bytes()).await.map_err(|e| CoreError::Llm(e.to_string()))?;
        }
        let out = tokio::time::timeout(std::time::Duration::from_secs(CALL_TIMEOUT_SECS), child.wait_with_output())
            .await
            .map_err(|_| CoreError::Llm(format!("le CLI `claude` n'a pas répondu en {CALL_TIMEOUT_SECS} s")))?
            .map_err(|e| CoreError::Llm(e.to_string()))?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let v: Value = serde_json::from_str(stdout.trim()).map_err(|_| {
            CoreError::Llm(format!("réponse illisible du CLI `claude` : {} {}", stdout.chars().take(300).collect::<String>(), String::from_utf8_lossy(&out.stderr).chars().take(300).collect::<String>()))
        })?;
        let text = v.get("result").and_then(Value::as_str).unwrap_or_default();
        if v.get("is_error").and_then(Value::as_bool).unwrap_or(false) || !out.status.success() && text.is_empty() {
            let detail = if text.is_empty() { String::from_utf8_lossy(&out.stderr).chars().take(400).collect::<String>() } else { text.to_owned() };
            let hint = if detail.contains("401") || detail.to_lowercase().contains("authenticate") {
                " Connectez le CLI à votre abonnement : lancez `claude` dans un terminal, puis /login."
            } else {
                ""
            };
            return Err(CoreError::Llm(format!("le CLI `claude` a échoué : {detail}.{hint}")));
        }
        let usage = v.get("usage");
        let n = |k: &str| usage.and_then(|u| u.get(k)).and_then(Value::as_u64).unwrap_or(0);
        self.usage.add(Some(n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens")), Some(n("output_tokens")));
        let (content, tool_calls) = parse_reply(text);
        Ok(ChatResponse { content, tool_calls })
    }

    fn take_usage(&self) -> super::Usage {
        self.usage.take()
    }

    async fn list_models(&self) -> CoreResult<Vec<String>> {
        let out = tokio::process::Command::new("claude")
            .arg("--version")
            .output()
            .await
            .map_err(|e| CoreError::Llm(format!("CLI `claude` introuvable ({e}). Installez Claude Code puis connectez-vous (`claude`, /login).")))?;
        if !out.status.success() {
            return Err(CoreError::Llm("le CLI `claude` ne répond pas".into()));
        }
        Ok(["claude-sonnet-5-5", "claude-opus-5-5", "claude-haiku-5-5", "sonnet", "opus"].map(String::from).to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tool_calls_and_text() {
        let (text, calls) = parse_reply("Je lis le fichier.\n<tool_calls>[{\"name\":\"fs_read\",\"arguments\":{\"path\":\"a.txt\"}}]</tool_calls>");
        assert_eq!(text, "Je lis le fichier.");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "fs_read");
        assert_eq!(calls[0].arguments["path"], "a.txt");
    }

    #[test]
    fn plain_answer_has_no_calls_and_bad_json_is_text() {
        assert_eq!(parse_reply("Terminé.").1.len(), 0);
        let (text, calls) = parse_reply("x <tool_calls>pas du json</tool_calls>");
        assert!(calls.is_empty());
        assert!(text.contains("pas du json"));
    }

    #[test]
    fn prompt_keeps_roles_and_tool_results() {
        let msgs = vec![
            ChatMessage::system("Tu es utile."),
            ChatMessage::user("Bonjour"),
            ChatMessage::assistant("", vec![ToolCall { id: "1".into(), name: "fs_list".into(), arguments: json!({}) }]),
            ChatMessage::tool_result("1", "a.txt"),
        ];
        let (system, body) = build_prompt(&msgs);
        assert!(system.contains("Tu es utile."));
        assert!(body.contains("[Utilisateur]\nBonjour"));
        assert!(body.contains("<tool_calls>"));
        assert!(body.contains("[Résultat d'outil 1]\na.txt"));
        assert!(body.ends_with("[Assistant]\n"));
    }
}
