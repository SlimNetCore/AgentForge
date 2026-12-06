//! Nœuds non-IA d'un pipeline : condition, transformation, requête HTTP, script, attente.
//!
//! Un nœud est un « agent » dont les options portent un [`NodeConfig`] : il s'exécute sans modèle, de façon
//! déterministe, à la place d'un appel au LLM. Il reçoit la même consigne qu'un agent (tâche + sorties amont)
//! et ses gabarits y piochent avec `{{tache}}`, `{{sortie}}`, `{{sortie.champ}}`, `{{sortie:Nom}}`, `{{entree}}`.

use std::path::Path;
use std::time::Duration;

use forge_core::models::NodeConfig;
use regex::Regex;
use serde_json::Value;

/// Marqueurs rendus par un nœud « condition » : à utiliser comme condition des liens sortants.
pub const TRUE_MARK: &str = "[[VRAI]]";
pub const FALSE_MARK: &str = "[[FAUX]]";

const SECTION: &str = "\n\n# Sortie de ";
const MAX_WAIT_SECS: u64 = 3600;
const MAX_OUTPUT: usize = 200_000;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Consigne d'un nœud, découpée : la tâche, puis la sortie de chaque nœud amont.
#[derive(Debug, PartialEq, Eq)]
pub struct NodeInput<'a> {
    pub whole: &'a str,
    pub task: &'a str,
    /// (nom de l'agent amont, sa sortie), dans l'ordre.
    pub outputs: Vec<(&'a str, &'a str)>,
}

impl<'a> NodeInput<'a> {
    pub fn parse(input: &'a str) -> Self {
        let mut parts = input.split(SECTION);
        let task = parts.next().unwrap_or_default();
        let outputs = parts
            .map(|p| {
                let (title, body) = p.split_once('\n').unwrap_or((p, ""));
                // « Nom (Rôle) » : le rôle commence à la première parenthèse.
                let name = title.find(" (").map_or(title, |i| &title[..i]);
                (name.trim(), body)
            })
            .collect();
        Self { whole: input, task: task.strip_prefix("# Tâche\n").unwrap_or(task).trim(), outputs }
    }

    /// La donnée à traiter : la dernière sortie amont, ou la tâche s'il n'y en a pas.
    pub fn data(&self) -> &'a str {
        self.outputs.last().map_or(self.task, |(_, o)| o)
    }

    pub(crate) fn lookup(&self, key: &str) -> Option<String> {
        let key = key.trim();
        match key {
            "entree" | "entrée" | "input" => return Some(self.whole.to_owned()),
            "tache" | "tâche" | "task" => return Some(self.task.to_owned()),
            "sortie" | "output" => return Some(self.data().to_owned()),
            _ => {}
        }
        if let Some(name) = key.strip_prefix("sortie:") {
            return self.outputs.iter().rev().find(|(n, _)| n.eq_ignore_ascii_case(name.trim())).map(|(_, o)| (*o).to_owned());
        }
        let path = key.strip_prefix("sortie.").or_else(|| key.strip_prefix("output."))?;
        field(self.data(), path).map(|v| text_of(&v))
    }

    /// Remplace les `{{…}}` du gabarit ; une variable inconnue est une erreur (mieux qu'un texte troué).
    pub fn render(&self, template: &str) -> Result<String, String> {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let Some(end) = after.find("}}") else { return Err("gabarit : « {{ » sans « }} »".to_owned()) };
            let key = &after[..end];
            out.push_str(&self.lookup(key).ok_or_else(|| format!("gabarit : variable « {{{{{}}}}} » introuvable dans la consigne reçue", key.trim()))?);
            rest = &after[end + 2..];
        }
        out.push_str(rest);
        Ok(out)
    }
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Champ d'un JSON contenu dans `text`, par chemin pointé (`client.nom`, `lignes.0.prix`).
fn field(text: &str, path: &str) -> Option<Value> {
    // Après un nœud « condition », la donnée suit le marqueur.
    let text = text.trim_start();
    let text = text.strip_prefix(TRUE_MARK).or_else(|| text.strip_prefix(FALSE_MARK)).unwrap_or(text);
    let mut v = crate::structured::extract_json(text)?;
    for part in path.split('.').map(str::trim).filter(|p| !p.is_empty()) {
        v = match v {
            Value::Object(mut m) => m.remove(part)?,
            Value::Array(mut a) => {
                let i: usize = part.parse().ok()?;
                (i < a.len()).then(|| a.swap_remove(i))?
            }
            _ => return None,
        };
    }
    Some(v)
}

/// Évalue une règle sur la donnée. Formes : `contains:texte`, `not_contains:texte`, `regex:motif`,
/// `champ == valeur`, `champ != valeur`, `champ > 3` (aussi `>=`, `<`, `<=`), `champ` seul (présent et non vide).
pub fn evaluate(rule: &str, data: &str) -> Result<bool, String> {
    let rule = rule.trim();
    if rule.is_empty() {
        return Err("la règle de la condition est vide".to_owned());
    }
    if let Some(pattern) = rule.strip_prefix("regex:") {
        let re = Regex::new(pattern.trim()).map_err(|e| format!("expression régulière invalide : {e}"))?;
        return Ok(re.is_match(data));
    }
    if rule.starts_with("contains:") || rule.starts_with("not_contains:") {
        return Ok(crate::graph::condition_holds(rule, data));
    }
    for op in ["==", "!=", ">=", "<=", ">", "<"] {
        let Some((left, right)) = rule.split_once(op) else { continue };
        let actual = field(data, left.trim()).map(|v| text_of(&v));
        let expected = right.trim().trim_matches(['"', '\'']);
        let Some(actual) = actual else { return Ok(op == "!=") };
        return Ok(match (op, actual.trim().parse::<f64>(), expected.parse::<f64>()) {
            ("==", Ok(a), Ok(b)) => (a - b).abs() < f64::EPSILON,
            ("!=", Ok(a), Ok(b)) => (a - b).abs() >= f64::EPSILON,
            (">", Ok(a), Ok(b)) => a > b,
            (">=", Ok(a), Ok(b)) => a >= b,
            ("<", Ok(a), Ok(b)) => a < b,
            ("<=", Ok(a), Ok(b)) => a <= b,
            ("==", ..) => actual.trim().eq_ignore_ascii_case(expected),
            ("!=", ..) => !actual.trim().eq_ignore_ascii_case(expected),
            _ => return Err(format!("« {op} » compare des nombres : « {} » ou « {expected} » n'en est pas un", actual.trim())),
        });
    }
    // Champ seul : présent, et ni vide, ni faux, ni nul.
    Ok(field(data, rule).is_some_and(|v| !matches!(v, Value::Null | Value::Bool(false)) && v != Value::String(String::new())))
}

fn clip(mut s: String) -> String {
    if s.len() > MAX_OUTPUT {
        let cut = (0..=MAX_OUTPUT).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
        s.truncate(cut);
        s.push_str("\n… (sortie tronquée)");
    }
    s
}

async fn http(method: &str, url: &str, headers: &str, body: &str, timeout: Duration) -> Result<String, String> {
    let method = reqwest::Method::from_bytes(method.trim().to_uppercase().as_bytes()).map_err(|_| format!("méthode HTTP inconnue : {method}"))?;
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("l'adresse doit commencer par http:// ou https:// : {url}"));
    }
    let client = reqwest::Client::builder().timeout(timeout).build().map_err(|e| e.to_string())?;
    let mut req = client.request(method.clone(), url);
    for line in headers.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (name, value) = line.split_once(':').ok_or_else(|| format!("en-tête illisible (attendu « Nom: valeur ») : {line}"))?;
        req = req.header(name.trim(), value.trim());
    }
    if !body.trim().is_empty() && method != reqwest::Method::GET {
        if !headers.to_lowercase().contains("content-type") && serde_json::from_str::<Value>(body).is_ok() {
            req = req.header("content-type", "application/json");
        }
        req = req.body(body.to_owned());
    }
    let resp = req.send().await.map_err(|e| format!("requête {method} {url} impossible : {e}"))?;
    let status = resp.status();
    let text = clip(resp.text().await.map_err(|e| e.to_string())?);
    if status.is_success() { Ok(text) } else { Err(format!("{method} {url} a répondu {status} :\n{text}")) }
}

async fn script(command: &str, data: &str, workdir: &Path, timeout: Duration) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    if command.trim().is_empty() {
        return Err("la commande du script est vide".to_owned());
    }
    forge_core::policy::check_host_commands()?;
    let mut cmd = if cfg!(windows) {
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/C").arg(command);
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c").arg(command);
        c
    };
    cmd.current_dir(workdir).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("impossible de lancer la commande : {e}"))?;
    // La donnée arrive sur l'entrée standard : jamais collée dans la ligne de commande (pas d'injection).
    if let Some(mut stdin) = child.stdin.take() {
        let data = data.to_owned();
        tokio::spawn(async move {
            let _ = stdin.write_all(data.as_bytes()).await;
        });
    }
    let out = tokio::time::timeout(timeout, child.wait_with_output()).await.map_err(|_| format!("commande arrêtée : délai de {} s dépassé", timeout.as_secs()))?.map_err(|e| e.to_string())?;
    let stdout = clip(String::from_utf8_lossy(&out.stdout).trim_end().to_owned());
    if out.status.success() {
        Ok(stdout)
    } else {
        Err(format!("la commande a échoué ({}) :\n{}\n{stdout}", out.status, String::from_utf8_lossy(&out.stderr).trim_end()))
    }
}

/// Exécute le nœud sur la consigne reçue. `timeout_secs` = délai de l'agent (0 = 120 s pour HTTP et script).
pub async fn run(cfg: &NodeConfig, input: &str, workdir: &Path, timeout_secs: u64) -> Result<String, String> {
    let parsed = NodeInput::parse(input);
    let timeout = if timeout_secs > 0 { Duration::from_secs(timeout_secs) } else { DEFAULT_TIMEOUT };
    match cfg {
        NodeConfig::Transform { template } => parsed.render(template),
        NodeConfig::Condition { rule } => {
            let data = parsed.data();
            let verdict = evaluate(&parsed.render(rule)?, data)?;
            Ok(format!("{}\n\n{data}", if verdict { TRUE_MARK } else { FALSE_MARK }))
        }
        NodeConfig::Http { method, url, headers, body } => http(method, &parsed.render(url)?, &parsed.render(headers)?, &parsed.render(body)?, timeout).await,
        NodeConfig::Script { command } => script(command, parsed.data(), workdir, timeout).await,
        NodeConfig::Wait { seconds } => {
            tokio::time::sleep(Duration::from_secs((*seconds).min(MAX_WAIT_SECS))).await;
            Ok(parsed.data().to_owned())
        }
        // Lancé par l'orchestrateur lui-même (il faut créer et suivre une exécution) : voir `Orchestrator::exec`.
        NodeConfig::Pipeline { .. } => Err("un nœud « sous-pipeline » ne s'exécute que dans un pipeline en mode graphe (ni au banc d'essai, ni en mode harnais)".to_owned()),
    }
}

/// Consigne d'un sous-pipeline : le gabarit rendu, ou la donnée reçue s'il est vide.
pub fn subpipeline_input(template: &str, input: &str) -> Result<String, String> {
    let parsed = NodeInput::parse(input);
    if template.trim().is_empty() { Ok(parsed.data().to_owned()) } else { parsed.render(template) }
}

/// Résultat lisible d'une exécution (`{"outputs": {nom: texte}}`) : le texte seul s'il n'y a qu'une sortie,
/// sinon chaque sortie sous le nom de son agent.
pub fn result_text(output: &Value) -> String {
    let Some(outputs) = output.get("outputs").and_then(Value::as_object) else {
        return output.as_str().map_or_else(|| if output.is_null() { String::new() } else { output.to_string() }, str::to_owned);
    };
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    match outputs.len() {
        1 => outputs.values().next().map(text).unwrap_or_default(),
        _ => outputs.iter().map(|(name, v)| format!("## {name}\n{}", text(v))).collect::<Vec<_>>().join("\n\n"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const INPUT: &str = "# Tâche\nTraiter la commande 42\n\n# Sortie de Alice (PO (senior))\nspécification\n\n# Sortie de Extracteur (Analyste)\n```json\n{\"client\": {\"nom\": \"Durand\"}, \"total\": 120.5, \"lignes\": [{\"ref\": \"A1\"}], \"urgent\": false}\n```";

    #[test]
    fn input_is_split_into_task_and_upstream_outputs() {
        let p = NodeInput::parse(INPUT);
        assert_eq!(p.task, "Traiter la commande 42");
        assert_eq!(p.outputs.iter().map(|(n, _)| *n).collect::<Vec<_>>(), vec!["Alice", "Extracteur"]);
        assert_eq!(p.outputs[0].1, "spécification");
        assert!(p.data().contains("Durand"));
        assert_eq!(NodeInput::parse("juste une tâche").data(), "juste une tâche");
    }

    #[test]
    fn templates_read_task_outputs_and_json_fields() {
        let p = NodeInput::parse(INPUT);
        assert_eq!(p.render("{{tache}} pour {{ sortie.client.nom }} : {{sortie.total}} € ({{sortie.lignes.0.ref}}) / {{sortie:alice}}").unwrap(), "Traiter la commande 42 pour Durand : 120.5 € (A1) / spécification");
        assert!(p.render("{{sortie.absent}}").unwrap_err().contains("sortie.absent"));
        assert!(p.render("{{oups").unwrap_err().contains("sans"));
    }

    #[test]
    fn rules_compare_text_numbers_and_presence() {
        let data = NodeInput::parse(INPUT).data();
        for (rule, expected) in [
            ("total > 100", true),
            ("total <= 100", false),
            ("client.nom == durand", true),
            ("client.nom != \"Durand\"", false),
            ("absent != x", true),
            ("absent == x", false),
            ("client.nom", true),
            ("urgent", false),
            ("contains:durand", true),
            ("not_contains:durand", false),
            ("regex:\"ref\":\\s*\"A\\d\"", true),
        ] {
            assert_eq!(evaluate(rule, data), Ok(expected), "{rule}");
        }
        assert!(evaluate("client.nom > 3", data).is_err());
        assert!(evaluate("regex:(", data).is_err());
        assert!(evaluate("  ", data).is_err());
    }

    #[tokio::test]
    async fn nodes_run_without_a_model() {
        let dir = std::env::temp_dir();
        let cond = run(&NodeConfig::Condition { rule: "total > 100".into() }, INPUT, &dir, 0).await.unwrap();
        assert!(cond.starts_with(TRUE_MARK) && cond.contains("Durand"));
        assert!(run(&NodeConfig::Condition { rule: "total > 500".into() }, INPUT, &dir, 0).await.unwrap().starts_with(FALSE_MARK));
        assert_eq!(run(&NodeConfig::Transform { template: "Client : {{sortie.client.nom}}".into() }, INPUT, &dir, 0).await.unwrap(), "Client : Durand");
        assert_eq!(run(&NodeConfig::Wait { seconds: 0 }, "x", &dir, 0).await.unwrap(), "x");
        assert!(run(&NodeConfig::Pipeline { pipeline_id: "p".into(), input: String::new() }, "x", &dir, 0).await.unwrap_err().contains("mode graphe"));
        assert_eq!(subpipeline_input("", INPUT).unwrap(), NodeInput::parse(INPUT).data());
        assert_eq!(subpipeline_input("Client {{sortie.client.nom}}", INPUT).unwrap(), "Client Durand");
        assert_eq!(result_text(&serde_json::json!({ "outputs": { "Rédacteur": "texte" } })), "texte");
        assert_eq!(result_text(&serde_json::json!({ "outputs": { "A": "un", "B": "deux" } })), "## A\nun\n\n## B\ndeux");
        // Le script reçoit la donnée sur son entrée standard.
        let echo = if cfg!(windows) { "findstr Durand" } else { "grep Durand" };
        assert!(run(&NodeConfig::Script { command: echo.into() }, INPUT, &dir, 0).await.unwrap().contains("Durand"));
        assert!(run(&NodeConfig::Script { command: "exit 3".into() }, INPUT, &dir, 0).await.unwrap_err().contains("échoué"));
        assert!(run(&NodeConfig::Http { method: "GET".into(), url: "ftp://x".into(), headers: String::new(), body: String::new() }, INPUT, &dir, 0).await.unwrap_err().contains("http://"));
    }
}
