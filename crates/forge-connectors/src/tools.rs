//! Outils exposés aux agents (trait `forge_core::runtime::Tool`) au-dessus des connecteurs.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_core::llm::ToolSpec;
use forge_core::runtime::{Tool, ToolRegistry};
use serde_json::{json, Value};

use crate::docker::{DockerSandbox, SandboxSpec};
use crate::forge::{GitForge, NewPullRequest};
use crate::git::LocalGit;
use crate::tracker::IssueTracker;
use crate::workspace::Workspace;

type Handler = Arc<dyn Fn(Value) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>> + Send + Sync>;

struct FnTool {
    spec: ToolSpec,
    handler: Handler,
}

#[async_trait]
impl Tool for FnTool {
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }
    async fn call(&self, args: Value) -> Result<String, String> {
        (self.handler)(args).await
    }
}

pub(crate) fn tool<F, Fut>(name: &str, description: &str, properties: Value, required: &[&str], f: F) -> Arc<dyn Tool>
where
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<String, String>> + Send + 'static,
{
    Arc::new(FnTool {
        spec: ToolSpec {
            name: name.to_owned(),
            description: description.to_owned(),
            parameters: json!({"type": "object", "properties": properties, "required": required}),
        },
        handler: Arc::new(move |args| Box::pin(f(args))),
    })
}

/// Outil dont le schéma d'entrée est fourni tel quel (outils MCP).
pub fn raw_tool<F, Fut>(name: &str, description: &str, parameters: Value, f: F) -> Arc<dyn Tool>
where
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<String, String>> + Send + 'static,
{
    Arc::new(FnTool {
        spec: ToolSpec { name: name.to_owned(), description: description.to_owned(), parameters },
        handler: Arc::new(move |args| Box::pin(f(args))),
    })
}

pub(crate) fn arg(args: &Value, key: &str) -> Result<String, String> {
    args.get(key).and_then(Value::as_str).map(str::to_owned).ok_or_else(|| {
        format!("appel incomplet : l'argument obligatoire `{key}` (texte) manque. Rien n'a été fait ; refais l'appel avec tous ses arguments.")
    })
}

pub(crate) fn arg_u32(args: &Value, key: &str) -> Result<u32, String> {
    args.get(key).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).ok_or_else(|| format!("missing integer argument '{key}'"))
}

pub(crate) fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Erreur d'accès à un fichier, avec le chemin demandé : « introuvable » dit quoi vérifier.
fn fs_err<E: std::fmt::Display>(path: &str, e: E) -> String {
    let e = e.to_string();
    let shown = if path.is_empty() { "(racine)" } else { path };
    if e.contains("os error 2") || e.contains("os error 3") {
        format!("introuvable : `{shown}` n'existe pas dans le workspace. Les chemins sont relatifs à sa racine ; vérifie les noms avec `fs_list`.")
    } else {
        format!("`{shown}` : {e}")
    }
}

pub(crate) fn s(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

/// Contexte d'une tâche : le workspace et, selon la configuration, les connecteurs disponibles.
pub struct ToolKit {
    pub workspace: Workspace,
    pub tracker: Option<Arc<dyn IssueTracker>>,
    pub forge: Option<Arc<dyn GitForge>>,
    /// Token Git (HTTPS) pour le push.
    pub git_token: Option<String>,
    pub git_author: (String, String),
    pub sandbox: Option<Arc<DockerSandbox>>,
    /// Image Docker utilisée par `run_tests`.
    pub test_image: String,
}

impl ToolKit {
    /// Enregistre tous les outils disponibles dans le registre.
    pub fn register(&self, reg: &mut ToolRegistry) {
        self.register_files(reg);
        crate::harness_tools::register(&self.workspace, reg);
        // Les outils Git n'ont de sens que si le dossier de travail est un dépôt.
        if self.workspace.root().join(".git").exists() {
            self.register_git(reg);
        }
        if let Some(t) = &self.tracker {
            register_tracker(reg, t.clone());
        }
        if let Some(f) = &self.forge {
            register_forge(reg, f.clone());
        }
        if let Some(sb) = &self.sandbox {
            self.register_sandbox(reg, sb.clone());
        }
    }

    fn register_files(&self, reg: &mut ToolRegistry) {
        let ws = self.workspace.clone();
        reg.register(tool(
            "fs_read",
            "Lit un fichier du workspace. Un long fichier est coupé dans la conversation : lis la partie utile avec `start_line` et `end_line`.",
            json!({
                "path": s("chemin relatif"),
                "start_line": {"type": "integer", "description": "première ligne à lire (à partir de 1)"},
                "end_line": {"type": "integer", "description": "dernière ligne à lire"}
            }),
            &["path"],
            {
                let ws = ws.clone();
                move |a| {
                    let ws = ws.clone();
                    async move {
                        let path = arg(&a, "path")?;
                        let content = ws.read_file(&path).await.map_err(|e| fs_err(&path, e))?;
                        let from = a.get("start_line").and_then(Value::as_u64);
                        let to = a.get("end_line").and_then(Value::as_u64);
                        if from.is_none() && to.is_none() {
                            return Ok(content);
                        }
                        let start = usize::try_from(from.unwrap_or(1).max(1)).unwrap_or(1);
                        let end = to.map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(usize::MAX));
                        let slice: Vec<&str> = content.lines().enumerate().filter(|(i, _)| i + 1 >= start && *i < end).map(|(_, l)| l).collect();
                        Ok(format!("[lignes {start}–{} sur {}]\n{}", start + slice.len().saturating_sub(1), content.lines().count(), slice.join("\n")))
                    }
                }
            },
        ));
        reg.register(tool(
            "fs_write",
            "Écrit (remplace) un fichier du workspace. Un long fichier s'écrit en plusieurs appels d'au plus 200 lignes : \
             le premier crée le fichier, les suivants ajoutent la suite avec `append: true`.",
            json!({
                "path": s("chemin relatif"),
                "content": s("contenu à écrire"),
                "append": {"type": "boolean", "description": "true = ajouter à la fin du fichier au lieu de le remplacer"}
            }),
            &["path", "content"],
            {
                let ws = ws.clone();
                move |a| {
                    let ws = ws.clone();
                    async move {
                        let path = arg(&a, "path")?;
                        let content = arg(&a, "content")?;
                        if a.get("append").and_then(Value::as_bool).unwrap_or(false) {
                            ws.append_file(&path, &content).await.map_err(err)?;
                            return Ok(format!("ajouté à la fin : {path}"));
                        }
                        ws.write_file(&path, &content).await.map_err(err)?;
                        Ok(format!("écrit : {path}"))
                    }
                }
            },
        ));
        reg.register(tool("fs_list", "Liste un dossier du workspace.", json!({"path": s("dossier relatif, '' = racine")}), &[], {
            move |a| {
                let ws = ws.clone();
                async move {
                    let path = a.get("path").and_then(Value::as_str).unwrap_or("").to_owned();
                    Ok(ws.list_dir(&path).await.map_err(|e| fs_err(&path, e))?.join("\n"))
                }
            }
        }));
    }

    fn register_git(&self, reg: &mut ToolRegistry) {
        let git = LocalGit::at(self.workspace.root());
        reg.register(tool("git_create_branch", "Crée et sélectionne une branche (ex. feat/jira-123).", json!({"name": s("nom de branche")}), &["name"], {
            let git = git.clone();
            move |a| {
                let git = git.clone();
                async move {
                    let name = arg(&a, "name")?;
                    git.create_branch(&name).await.map_err(err)?;
                    Ok(format!("branche créée : {name}"))
                }
            }
        }));
        let (author, email) = self.git_author.clone();
        reg.register(tool("git_commit", "Commit de tous les changements du workspace.", json!({"message": s("message de commit")}), &["message"], {
            let git = git.clone();
            move |a| {
                let (git, author, email) = (git.clone(), author.clone(), email.clone());
                async move { git.commit_all(&arg(&a, "message")?, &author, &email).await.map_err(err) }
            }
        }));
        let token = self.git_token.clone();
        reg.register(tool("git_push", "Pousse la branche vers origin.", json!({"branch": s("nom de branche")}), &["branch"], {
            move |a| {
                let (git, token) = (git.clone(), token.clone());
                async move {
                    let branch = arg(&a, "branch")?;
                    git.push(&branch, token.as_deref()).await.map_err(err)?;
                    Ok(format!("poussé : {branch}"))
                }
            }
        }));
    }

    fn register_sandbox(&self, reg: &mut ToolRegistry, sb: Arc<DockerSandbox>) {
        let (root, image) = (self.workspace.root().to_owned(), self.test_image.clone());
        reg.register(tool(
            "run_tests",
            "Exécute une commande de test/build dans un conteneur Docker éphémère isolé (sans réseau).",
            json!({"command": s("commande shell, ex. 'cargo test'")}),
            &["command"],
            move |a| {
                let (sb, root, image) = (sb.clone(), root.clone(), image.clone());
                async move {
                    let spec = SandboxSpec {
                        image,
                        cmd: vec!["sh".into(), "-c".into(), arg(&a, "command")?],
                        workspace: root,
                        timeout: Duration::from_secs(600),
                        memory_mb: 2048,
                        network: false,
                    };
                    let r = sb.run(&spec).await.map_err(err)?;
                    let report = format!("exit={} timed_out={}\n{}", r.exit_code, r.timed_out, r.output);
                    // Tests en échec : observation d'erreur pour que l'agent corrige.
                    if r.exit_code == 0 { Ok(report) } else { Err(report) }
                }
            },
        ));
    }
}

fn register_tracker(reg: &mut ToolRegistry, t: Arc<dyn IssueTracker>) {
    reg.register(tool("issue_get", "Lit un ticket (clé, résumé, description, statut).", json!({"key": s("ex. PROJ-123")}), &["key"], {
        let t = t.clone();
        move |a| {
            let t = t.clone();
            async move {
                let i = t.get_issue(&arg(&a, "key")?).await.map_err(err)?;
                Ok(format!("{} [{}] ({})\n{}\n\n{}", i.key, i.status, i.issue_type, i.summary, i.description))
            }
        }
    }));
    reg.register(tool("issue_search", "Recherche des tickets (JQL).", json!({"query": s("requête JQL")}), &["query"], {
        let t = t.clone();
        move |a| {
            let t = t.clone();
            async move {
                let list = t.search(&arg(&a, "query")?, 25).await.map_err(err)?;
                Ok(list.iter().map(|i| format!("{} [{}] {}", i.key, i.status, i.summary)).collect::<Vec<_>>().join("\n"))
            }
        }
    }));
    reg.register(tool("issue_comment", "Ajoute un commentaire (ex. critères d'acceptation) à un ticket.", json!({"key": s("clé"), "body": s("commentaire")}), &["key", "body"], {
        let t = t.clone();
        move |a| {
            let t = t.clone();
            async move {
                t.add_comment(&arg(&a, "key")?, &arg(&a, "body")?).await.map_err(err)?;
                Ok("commentaire ajouté".into())
            }
        }
    }));
    reg.register(tool("issue_transition", "Change le statut d'un ticket.", json!({"key": s("clé"), "status": s("nom du statut/transition")}), &["key", "status"], {
        let t = t.clone();
        move |a| {
            let t = t.clone();
            async move {
                t.transition(&arg(&a, "key")?, &arg(&a, "status")?).await.map_err(err)?;
                Ok("statut mis à jour".into())
            }
        }
    }));
    reg.register(tool(
        "issue_create_subtask",
        "Crée une sous-tâche technique.",
        json!({"parent_key": s("ticket parent"), "summary": s("titre"), "description": s("description")}),
        &["parent_key", "summary"],
        move |a| {
            let t = t.clone();
            async move {
                let desc = a.get("description").and_then(Value::as_str).unwrap_or("").to_owned();
                let i = t.create_subtask(&arg(&a, "parent_key")?, &arg(&a, "summary")?, &desc).await.map_err(err)?;
                Ok(format!("sous-tâche créée : {}", i.key))
            }
        },
    ));
}

fn register_forge(reg: &mut ToolRegistry, f: Arc<dyn GitForge>) {
    let reference = |a: &Value| a.get("ref").and_then(Value::as_str).map(str::to_owned);
    reg.register(tool(
        "repo_list",
        "Liste un dossier du dépôt distant (GitHub/GitLab) auquel tu es connecté, sans clone local.",
        json!({"path": s("dossier relatif ('' = racine)"), "ref": s("branche, tag ou commit (facultatif)")}),
        &[],
        {
            let f = f.clone();
            move |a| {
                let f = f.clone();
                async move {
                    let path = a.get("path").and_then(Value::as_str).unwrap_or("").to_owned();
                    let files = f.list_files(&path, reference(&a).as_deref()).await.map_err(err)?;
                    Ok(if files.is_empty() { "(dossier vide)".into() } else { files.join("\n") })
                }
            }
        },
    ));
    reg.register(tool(
        "repo_read",
        "Lit un fichier texte du dépôt distant (GitHub/GitLab) auquel tu es connecté, sans clone local.",
        json!({"path": s("chemin relatif du fichier"), "ref": s("branche, tag ou commit (facultatif)")}),
        &["path"],
        {
            let f = f.clone();
            move |a| {
                let f = f.clone();
                async move {
                    let text = f.read_file(&arg(&a, "path")?, reference(&a).as_deref()).await.map_err(err)?;
                    let total = text.chars().count();
                    Ok(if total > 150_000 { format!("{}\n\n[… tronqué : 150000 caractères sur {total}]", text.chars().take(150_000).collect::<String>()) } else { text })
                }
            }
        },
    ));
    reg.register(tool(
        "pr_create",
        "Ouvre une Merge/Pull Request.",
        json!({"title": s("titre"), "description": s("description"), "source_branch": s("branche source"), "target_branch": s("branche cible")}),
        &["title", "source_branch", "target_branch"],
        {
            let f = f.clone();
            move |a| {
                let f = f.clone();
                async move {
                    let pr = f
                        .create_pull_request(&NewPullRequest {
                            title: arg(&a, "title")?,
                            description: a.get("description").and_then(Value::as_str).unwrap_or("").to_owned(),
                            source_branch: arg(&a, "source_branch")?,
                            target_branch: arg(&a, "target_branch")?,
                        })
                        .await
                        .map_err(err)?;
                    Ok(format!("MR #{} : {}", pr.id, pr.url))
                }
            }
        },
    ));
    reg.register(tool("pr_diff", "Récupère le diff d'une MR/PR.", json!({"pr_id": s("identifiant")}), &["pr_id"], {
        let f = f.clone();
        move |a| {
            let f = f.clone();
            async move { f.get_diff(&arg(&a, "pr_id")?).await.map_err(err) }
        }
    }));
    reg.register(tool("pr_comment", "Publie un commentaire général sur une MR/PR.", json!({"pr_id": s("identifiant"), "body": s("commentaire")}), &["pr_id", "body"], {
        let f = f.clone();
        move |a| {
            let f = f.clone();
            async move {
                f.post_comment(&arg(&a, "pr_id")?, &arg(&a, "body")?).await.map_err(err)?;
                Ok("commentaire publié".into())
            }
        }
    }));
    reg.register(tool(
        "pr_line_comment",
        "Publie un commentaire ligne par ligne sur une MR/PR.",
        json!({"pr_id": s("identifiant"), "path": s("fichier"), "line": {"type": "integer"}, "body": s("commentaire")}),
        &["pr_id", "path", "line", "body"],
        {
            let f = f.clone();
            move |a| {
                let f = f.clone();
                async move {
                    f.post_line_comment(&arg(&a, "pr_id")?, &arg(&a, "path")?, arg_u32(&a, "line")?, &arg(&a, "body")?)
                        .await
                        .map_err(err)?;
                    Ok("commentaire de ligne publié".into())
                }
            }
        },
    ));
    reg.register(tool("pr_comments", "Liste les commentaires d'une MR/PR.", json!({"pr_id": s("identifiant")}), &["pr_id"], move |a| {
        let f = f.clone();
        async move {
            let list = f.list_comments(&arg(&a, "pr_id")?).await.map_err(err)?;
            Ok(list
                .iter()
                .map(|c| match (&c.path, c.line) {
                    (Some(p), Some(l)) => format!("{} @ {p}:{l} : {}", c.author, c.body),
                    _ => format!("{} : {}", c.author, c.body),
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
    }));
}
