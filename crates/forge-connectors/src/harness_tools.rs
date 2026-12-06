//! Outils de « harnais » : chercher dans le code, modifier un fichier par remplacement ciblé, lancer une
//! commande de build ou de test. Ce sont ceux dont un agent a besoin pour mener seul une refactorisation.

use std::path::Path;
use std::time::Duration;

use forge_core::runtime::ToolRegistry;
use serde_json::{json, Value};

use crate::tools::{arg, err, s, tool};
use crate::workspace::Workspace;

/// Dossiers jamais parcourus par la recherche (dépendances, sorties de build, métadonnées d'éditeur).
const SKIPPED_DIRS: &[&str] = &[".git", "node_modules", "target", "build", "dist", "out", ".idea", ".gradle", ".mvn", "__pycache__", ".venv"];
const MAX_FILE_BYTES: u64 = 1_000_000;
const MAX_OUTPUT_CHARS: usize = 12_000;

/// Programmes lancés sans demander : compilation, tests, gestionnaires de paquets, lecture git. Tout le reste est refusé.
const ALLOWED_PROGRAMS: &[&str] = &[
    "cargo", "rustc", "npm", "npx", "pnpm", "yarn", "node", "tsc", "mvn", "mvnw", "mvnw.cmd", "gradle", "gradlew", "gradlew.bat", "java", "javac", "python",
    "python3", "pip", "pytest", "go", "dotnet", "make", "git", "gh", "ls", "dir", "cat", "type", "echo", "pwd",
];
/// Lanceurs Windows de build, acceptés seulement par chemin relatif (ex. `.tools/maven/bin/mvn.cmd` téléchargé dans le workspace).
const RELATIVE_ONLY: &[&str] = &["mvn.cmd", "gradle.bat"];
/// Sous-commandes `gh` autorisées : tout ce qu'il faut pour une pull request, rien qui administre un compte ou un dépôt.
const ALLOWED_GH: &[(&str, &[&str])] = &[
    ("pr", &["create", "view", "list", "status", "checks", "diff", "comment", "review", "merge", "checkout", "ready"]),
    ("issue", &["view", "list", "comment"]),
    ("repo", &["view", "list"]),
    ("auth", &["status"]),
];
/// Sous-commandes git autorisées. `push` est permis (sans option destructrice) ; pas de reset, clean, rebase…
const ALLOWED_GIT: &[&str] =
    &["status", "diff", "log", "show", "branch", "add", "commit", "checkout", "switch", "stash", "ls-files", "rev-parse", "init", "remote", "push", "fetch", "pull", "merge", "tag"];

/// Refuse tout ce qui chaînerait ou redirigerait des commandes ; renvoie le programme et la ligne si elle est permise.
pub(crate) fn check_command(command: &str) -> Result<(), String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("commande vide".into());
    }
    if let Some(c) = command.chars().find(|c| matches!(c, '&' | '|' | ';' | '<' | '>' | '`' | '\n' | '\r') || *c == '$') {
        return Err(format!(
            "caractère `{}` interdit : une seule commande par appel, sans chaînage ni redirection. Utilise `cwd` pour changer de dossier.",
            c.escape_default()
        ));
    }
    let mut words = command.split_whitespace();
    let program = words.next().unwrap_or_default();
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    let relative = !program.starts_with(['/', '\\']) && !program.contains(':') && !program.contains("..");
    let local_launcher = RELATIVE_ONLY.contains(&name.as_str()) && relative;
    if !local_launcher && !ALLOWED_PROGRAMS.contains(&name.as_str()) {
        return Err(format!(
            "programme `{program}` non autorisé. Autorisés : {}. Pour autre chose, demande à l'utilisateur.",
            ALLOWED_PROGRAMS.join(", ")
        ));
    }
    if name == "git" {
        let rest: Vec<&str> = words.clone().collect();
        let sub = rest.iter().copied().find(|w| !w.starts_with('-')).unwrap_or_default();
        if !ALLOWED_GIT.contains(&sub) {
            return Err(format!("sous-commande git `{sub}` non autorisée. Autorisées : {}.", ALLOWED_GIT.join(", ")));
        }
        if sub == "push" && rest.iter().any(|a| matches!(*a, "-f" | "-d" | "--delete" | "--mirror" | "--prune") || a.starts_with("--force") || a.starts_with(':') || a.starts_with('+')) {
            return Err("`git push` : options destructrices (--force, --delete, suppression de branche) refusées.".into());
        }
    }
    if name == "gh" {
        let rest: Vec<&str> = words.filter(|w| !w.starts_with('-')).collect();
        let (group, action) = (rest.first().copied().unwrap_or_default(), rest.get(1).copied().unwrap_or_default());
        if !ALLOWED_GH.iter().any(|(g, actions)| *g == group && actions.contains(&action)) {
            let list: Vec<String> = ALLOWED_GH.iter().map(|(g, a)| format!("{g} {{{}}}", a.join("|"))).collect();
            return Err(format!("commande `gh {group} {action}` non autorisée. Autorisées : {}.", list.join(", ")));
        }
    }
    Ok(())
}

fn clip(text: &str) -> String {
    let n = text.chars().count();
    if n <= MAX_OUTPUT_CHARS {
        return text.to_owned();
    }
    let head: String = text.chars().take(MAX_OUTPUT_CHARS / 3).collect();
    let tail: String = text.chars().skip(n - MAX_OUTPUT_CHARS * 2 / 3).collect();
    format!("{head}\n[… {} caractères omis …]\n{tail}", n - MAX_OUTPUT_CHARS)
}

fn walk(dir: &Path, root: &Path, include: &[String], re: &regex::Regex, max: usize, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        if out.len() >= max {
            return;
        }
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_str()) {
                walk(&path, root, include, re, max, out);
            }
            continue;
        }
        if !ft.is_file() || e.metadata().map(|m| m.len() > MAX_FILE_BYTES).unwrap_or(true) {
            continue;
        }
        if !include.is_empty() && !path.extension().is_some_and(|x| include.iter().any(|i| i.eq_ignore_ascii_case(&x.to_string_lossy()))) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        for (i, line) in text.lines().enumerate() {
            if re.is_match(line) {
                out.push(format!("{rel}:{}: {}", i + 1, line.trim().chars().take(200).collect::<String>()));
                if out.len() >= max {
                    return;
                }
            }
        }
    }
}

/// Motif glob (`*`, `**`, `?`) vers expression régulière sur un chemin relatif à `/`.
fn glob_to_regex(glob: &str) -> Result<regex::Regex, String> {
    let glob = glob.trim().trim_start_matches("./").replace('\\', "/");
    let mut re = String::from("(?i)^");
    let chars: Vec<char> = glob.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' if chars.get(i + 1) == Some(&'*') => {
                // `**/` : zéro dossier ou plus ; `**` seul : n'importe quoi.
                if chars.get(i + 2) == Some(&'/') {
                    re.push_str("(?:.*/)?");
                    i += 3;
                } else {
                    re.push_str(".*");
                    i += 2;
                }
                continue;
            }
            '*' => re.push_str("[^/]*"),
            '?' => re.push_str("[^/]"),
            c => re.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    re.push('$');
    regex::Regex::new(&re).map_err(|e| format!("motif invalide : {e}"))
}

fn find_files(dir: &Path, root: &Path, re: &regex::Regex, max: usize, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        if out.len() >= max {
            return;
        }
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if !SKIPPED_DIRS.contains(&e.file_name().to_string_lossy().as_ref()) {
                find_files(&path, root, re, max, out);
            }
        } else {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            if re.is_match(&rel) {
                out.push(rel);
            }
        }
    }
}

pub(crate) fn register(ws: &Workspace, reg: &mut ToolRegistry) {
    let w = ws.clone();
    reg.register(tool(
        "fs_search",
        "Cherche une expression régulière dans les fichiers texte du workspace (comme grep). Renvoie `chemin:ligne: texte`.",
        json!({
            "pattern": s("expression régulière (ex. `import .*infrastructure`)"),
            "path": s("dossier où chercher, relatif ; vide = tout le workspace"),
            "extensions": s("extensions séparées par des virgules (ex. `java,ts`) ; vide = tous les fichiers texte"),
            "max_results": {"type": "integer", "description": "nombre maximal de lignes (100 par défaut, 500 au plus)"}
        }),
        &["pattern"],
        move |a| {
            let w = w.clone();
            async move {
                let pattern = arg(&a, "pattern")?;
                let re = regex::Regex::new(&pattern).map_err(|e| format!("expression régulière invalide : {e}"))?;
                let rel = a.get("path").and_then(Value::as_str).unwrap_or("").to_owned();
                let include: Vec<String> = a
                    .get("extensions")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .split(',')
                    .map(|x| x.trim().trim_start_matches('.').to_owned())
                    .filter(|x| !x.is_empty())
                    .collect();
                let max = a.get("max_results").and_then(Value::as_u64).map_or(100, |n| n.clamp(1, 500)) as usize;
                let start = w.resolve_path(&rel).await.map_err(err)?;
                let root = w.root().to_owned();
                let lines = tokio::task::spawn_blocking(move || {
                    let mut out = Vec::new();
                    walk(&start, &root, &include, &re, max, &mut out);
                    out
                })
                .await
                .map_err(err)?;
                Ok(if lines.is_empty() { "aucune correspondance".to_owned() } else { clip(&lines.join("\n")) })
            }
        },
    ));

    let w = ws.clone();
    reg.register(tool(
        "fs_find",
        "Trouve des fichiers par leur chemin avec un motif de type glob : `*` (hors dossiers), `**` (avec dossiers), `?`. \
         Ex. `**/*Controller.java`, `src/**/*.ts`. Renvoie les chemins relatifs.",
        json!({"pattern": s("motif glob (ex. `**/*.java`)"), "max_results": {"type": "integer", "description": "200 par défaut, 1000 au plus"}}),
        &["pattern"],
        move |a| {
            let w = w.clone();
            async move {
                let pattern = arg(&a, "pattern")?;
                let re = glob_to_regex(&pattern)?;
                let max = a.get("max_results").and_then(Value::as_u64).map_or(200, |n| n.clamp(1, 1000)) as usize;
                let root = w.root().to_owned();
                let found = tokio::task::spawn_blocking(move || {
                    let mut out = Vec::new();
                    find_files(&root, &root, &re, max, &mut out);
                    out
                })
                .await
                .map_err(err)?;
                Ok(if found.is_empty() { "aucun fichier".to_owned() } else { found.join("\n") })
            }
        },
    ));

    let w = ws.clone();
    reg.register(tool(
        "fs_edit",
        "Modifie un fichier en remplaçant un extrait exact par un autre. L'extrait `old` doit apparaître UNE seule fois \
         (sinon ajoute du contexte autour, ou utilise `replace_all`). Préfère cet outil à `fs_write` pour changer un fichier existant.",
        json!({
            "path": s("fichier relatif"),
            "old": s("texte exact à remplacer (espaces et retours à la ligne compris)"),
            "new": s("texte de remplacement"),
            "replace_all": {"type": "boolean", "description": "true = remplacer toutes les occurrences"}
        }),
        &["path", "old", "new"],
        move |a| {
            let w = w.clone();
            async move {
                let path = arg(&a, "path")?;
                let (old, new) = (arg(&a, "old")?, arg(&a, "new")?);
                if old.is_empty() {
                    return Err("`old` ne doit pas être vide (pour créer un fichier, utilise `fs_write`)".into());
                }
                let text = w.read_file(&path).await.map_err(|e| format!("`{path}` : {e}"))?;
                let count = text.matches(&old).count();
                let all = a.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
                if count == 0 {
                    return Err(format!("extrait introuvable dans `{path}` : relis le fichier avec `fs_read` et recopie l'extrait exactement."));
                }
                if count > 1 && !all {
                    return Err(format!("l'extrait apparaît {count} fois dans `{path}` : ajoute du contexte pour le rendre unique, ou passe `replace_all: true`."));
                }
                let updated = if all { text.replace(&old, &new) } else { text.replacen(&old, &new, 1) };
                w.write_file(&path, &updated).await.map_err(err)?;
                Ok(format!("modifié : {path} ({} remplacement(s))", if all { count } else { 1 }))
            }
        },
    ));

    let w = ws.clone();
    reg.register(tool(
        "shell_run",
        "Lance UNE commande de build, de test ou de lecture git dans le workspace (compilation, tests, gestionnaires de paquets). \
         Pas de chaînage (`&&`, `|`) ni de redirection : un appel = une commande ; `cwd` change de dossier. Renvoie la sortie ; \
         un code de sortie non nul est une erreur à corriger.",
        json!({
            "command": s("commande (ex. `mvn -q test`, `cargo test -p core`, `git status`)"),
            "cwd": s("dossier relatif où l'exécuter ; vide = racine du workspace"),
            "timeout_secs": {"type": "integer", "description": "délai maximal en secondes (120 par défaut, 900 au plus)"}
        }),
        &["command"],
        move |a| {
            let w = w.clone();
            async move {
                let command = arg(&a, "command")?;
                forge_core::policy::check_host_commands()?;
                check_command(&command)?;
                let cwd = w.resolve_path(a.get("cwd").and_then(Value::as_str).unwrap_or("")).await.map_err(err)?;
                let secs = a.get("timeout_secs").and_then(Value::as_u64).map_or(120, |n| n.clamp(5, 900));
                let mut cmd = if cfg!(windows) {
                    let mut c = tokio::process::Command::new("cmd");
                    c.arg("/C").arg(&command);
                    c
                } else {
                    let mut c = tokio::process::Command::new("sh");
                    c.arg("-c").arg(&command);
                    c
                };
                cmd.current_dir(&cwd).kill_on_drop(true).stdin(std::process::Stdio::null());
                // Les secrets de l'environnement ne sont pas transmis aux commandes lancées par un agent.
                for (k, _) in std::env::vars() {
                    let up = k.to_ascii_uppercase();
                    if ["KEY", "TOKEN", "SECRET", "PASSWORD"].iter().any(|w| up.contains(w)) {
                        cmd.env_remove(k);
                    }
                }
                let run = tokio::time::timeout(Duration::from_secs(secs), cmd.output()).await;
                let out = match run {
                    Err(_) => return Err(format!("délai dépassé ({secs} s) : commande interrompue. Relance-la avec un `timeout_secs` plus grand ou une cible plus petite.")),
                    Ok(Err(e)) => return Err(format!("impossible de lancer la commande : {e}")),
                    Ok(Ok(o)) => o,
                };
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    if out.stderr.is_empty() { String::new() } else { format!("\n[stderr]\n{}", String::from_utf8_lossy(&out.stderr)) }
                );
                let report = format!("exit={}\n{}", out.status.code().map_or("?".to_owned(), |c| c.to_string()), clip(text.trim()));
                if out.status.success() { Ok(report) } else { Err(report) }
            }
        },
    ));
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn allows_builds_and_refuses_chaining_and_unknown_programs() {
        assert!(check_command("mvn -q test").is_ok());
        assert!(check_command("git status").is_ok());
        assert!(check_command("C:\\tools\\Maven\\mvn.cmd test").is_err(), "chemin absolu refusé");
        assert!(check_command(".tools/maven/bin/mvn.cmd test").is_ok(), "lanceur local accepté");
        assert!(check_command("../x/mvn.cmd test").is_err());
        assert!(check_command("npm test && rm -rf /").is_err());
        assert!(check_command("cat a.txt | sh").is_err());
        assert!(check_command("echo $(whoami)").is_err());
        assert!(check_command("rm -rf node_modules").is_err());
        assert!(check_command("git push -u origin feature/x").is_ok());
        assert!(check_command("git push --force origin main").is_err());
        assert!(check_command("git push origin :main").is_err());
        assert!(check_command("git reset --hard").is_err());
        assert!(check_command("gh pr create --title t --body b").is_ok());
        assert!(check_command("gh pr merge 3 --squash").is_ok());
        assert!(check_command("gh repo delete x").is_err());
        assert!(check_command("gh api -X DELETE /repos/x/y").is_err());
        assert!(check_command("git -C . status").is_err(), "option avec valeur : refusée par prudence");
    }

    #[tokio::test]
    async fn search_edit_and_run_work_inside_the_workspace() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).expect("mkdir");
        std::fs::create_dir_all(dir.path().join("node_modules")).expect("mkdir");
        std::fs::write(dir.path().join("src/A.java"), "class A {
  int x = 1;
  int y = 1;
}
").expect("write");
        std::fs::write(dir.path().join("node_modules/B.java"), "int x = 1;").expect("write");
        let mut reg = ToolRegistry::new();
        register(&Workspace::create(dir.path()).await.expect("ws"), &mut reg);
        let call = |name: &'static str, args: Value| {
            let t = reg.get(name).expect("tool").clone();
            async move { t.call(args).await }
        };
        let found = call("fs_search", json!({"pattern": "int x", "extensions": "java"})).await.expect("search");
        assert!(found.contains("src/A.java:2") && !found.contains("node_modules"), "{found}");
        // Deux occurrences : refusé sans replace_all, puis accepté.
        let ambiguous = call("fs_edit", json!({"path": "src/A.java", "old": "= 1;", "new": "= 2;"})).await;
        assert!(ambiguous.is_err_and(|e| e.contains("2 fois")));
        call("fs_edit", json!({"path": "src/A.java", "old": "= 1;", "new": "= 2;", "replace_all": true})).await.expect("edit");
        assert_eq!(std::fs::read_to_string(dir.path().join("src/A.java")).expect("read").matches("= 2;").count(), 2);
        let files = call("fs_find", json!({"pattern": "**/*.java"})).await.expect("find");
        assert_eq!(files, "src/A.java", "node_modules est ignoré");
        assert!(call("fs_find", json!({"pattern": "*.java"})).await.expect("find").contains("aucun"), "`*` ne traverse pas les dossiers");
        let out = call("shell_run", json!({"command": "echo bonjour"})).await.expect("shell");
        assert!(out.contains("bonjour") && out.starts_with("exit=0"), "{out}");
        assert!(call("shell_run", json!({"command": "echo a && echo b"})).await.is_err());
    }
}
