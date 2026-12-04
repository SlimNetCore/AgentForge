//! Sources en lecture seule attachées à un agent : un fichier précis ou un dossier consultable,
//! distincts de son dossier de travail (où il écrit).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_core::runtime::ToolRegistry;
use serde_json::{json, Value};

use crate::tools::{arg, err, s, tool};
use crate::workspace::Workspace;

/// Taille maximale renvoyée à l'agent pour un fichier.
const MAX_CHARS: usize = 150_000;

#[derive(Debug, Clone)]
pub struct Source {
    /// Nom donné par l'utilisateur à la connexion (c'est ce nom que l'agent utilise).
    pub name: String,
    pub path: PathBuf,
}

/// Lit un fichier texte ou PDF ; le contenu trop long est tronqué avec une mention explicite.
async fn read_any(path: PathBuf) -> Result<String, String> {
    let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let text = if is_pdf {
        tokio::task::spawn_blocking(move || {
            std::panic::catch_unwind(|| pdf_extract::extract_text(&path))
                .map_err(|_| "PDF illisible".to_owned())?
                .map_err(|e| format!("PDF illisible : {e}"))
        })
        .await
        .map_err(err)??
    } else {
        let bytes = tokio::fs::read(&path).await.map_err(|e| format!("{} : {e}", path.display()))?;
        String::from_utf8(bytes).map_err(|_| "fichier binaire : seuls les fichiers texte et PDF sont lisibles".to_owned())?
    };
    if text.trim().is_empty() {
        return Err("aucun texte lisible dans ce fichier".into());
    }
    let total = text.chars().count();
    if total > MAX_CHARS {
        let cut: String = text.chars().take(MAX_CHARS).collect();
        return Ok(format!("{cut}\n\n[… contenu tronqué : {MAX_CHARS} caractères affichés sur {total}]"));
    }
    Ok(text)
}

fn find<'a>(sources: &'a [Source], name: &str) -> Result<&'a Source, String> {
    sources
        .iter()
        .find(|x| x.name.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| format!("source inconnue : « {name} ». Sources disponibles : {}", sources.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")))
}

/// Chemin confiné à la source : un fichier n'expose que lui-même, un dossier que son contenu.
async fn resolve(source: &Source, rel: &str) -> Result<PathBuf, String> {
    if source.path.is_file() {
        if !rel.trim().is_empty() && Path::new(rel.trim()).file_name() != source.path.file_name() {
            return Err(format!("« {} » est un fichier unique : laisse `path` vide", source.name));
        }
        return Ok(source.path.clone());
    }
    if !source.path.is_dir() {
        return Err(format!("la source « {} » est introuvable sur le disque", source.name));
    }
    let ws = Workspace::create(&source.path).await.map_err(err)?;
    ws.resolve_path(rel.trim()).await.map_err(err)
}

/// Enregistre `source_list` et `source_read` pour les sources données (rien si la liste est vide).
pub fn register_sources(reg: &mut ToolRegistry, sources: Vec<Source>) {
    if sources.is_empty() {
        return;
    }
    let names = sources.iter().map(|x| format!("« {} »", x.name)).collect::<Vec<_>>().join(", ");
    let sources = Arc::new(sources);

    let src = sources.clone();
    reg.register(tool(
        "source_list",
        &format!("Liste le contenu d'une source en lecture seule qui t'est attachée. Sources disponibles : {names}."),
        json!({"source": s("nom de la source"), "path": s("sous-dossier relatif (vide = racine)")}),
        &["source"],
        move |a: Value| {
            let src = src.clone();
            async move {
                let source = find(&src, &arg(&a, "source")?)?;
                let rel = a.get("path").and_then(Value::as_str).unwrap_or("");
                if source.path.is_file() {
                    return Ok(source.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                }
                let dir = resolve(source, rel).await?;
                let mut rd = tokio::fs::read_dir(&dir).await.map_err(err)?;
                let mut out = Vec::new();
                while let Some(e) = rd.next_entry().await.map_err(err)? {
                    let name = e.file_name().to_string_lossy().into_owned();
                    out.push(if e.file_type().await.map_err(err)?.is_dir() { format!("{name}/") } else { name });
                }
                out.sort();
                Ok(if out.is_empty() { "(dossier vide)".into() } else { out.join("\n") })
            }
        },
    ));

    let src = sources;
    reg.register(tool(
        "source_read",
        &format!("Lit un fichier (texte ou PDF) d'une source en lecture seule qui t'est attachée. Sources disponibles : {names}."),
        json!({"source": s("nom de la source"), "path": s("chemin relatif du fichier (vide si la source est un fichier unique)")}),
        &["source"],
        move |a: Value| {
            let src = src.clone();
            async move {
                let source = find(&src, &arg(&a, "source")?)?;
                let rel = a.get("path").and_then(Value::as_str).unwrap_or("");
                let path = resolve(source, rel).await?;
                if path.is_dir() {
                    return Err("c'est un dossier : utilise `source_list`".into());
                }
                read_any(path).await
            }
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn file_and_folder_sources_are_read_only_and_confined() {
        let dir = std::env::temp_dir().join(format!("forge-src-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("docs/sub"));
        let _ = std::fs::write(dir.join("docs/a.md"), "# A");
        let _ = std::fs::write(dir.join("docs/sub/b.txt"), "B");
        let _ = std::fs::write(dir.join("secret.txt"), "secret");
        let _ = std::fs::write(dir.join("notes.txt"), "note unique");

        let mut reg = ToolRegistry::new();
        register_sources(&mut reg, vec![Source { name: "Docs".into(), path: dir.join("docs") }, Source { name: "Notes".into(), path: dir.join("notes.txt") }]);
        let call = |name: &'static str, args: Value| {
            let t = reg.get(name).cloned();
            async move {
                match t {
                    Some(t) => t.call(args).await,
                    None => Err("outil absent".into()),
                }
            }
        };
        assert_eq!(call("source_list", json!({"source": "docs"})).await, Ok("a.md\nsub/".to_owned()));
        assert_eq!(call("source_read", json!({"source": "Docs", "path": "sub/b.txt"})).await, Ok("B".to_owned()));
        assert_eq!(call("source_read", json!({"source": "Notes"})).await, Ok("note unique".to_owned()));
        // Pas d'évasion hors de la source, ni vers un autre fichier que le fichier attaché.
        assert!(call("source_read", json!({"source": "Docs", "path": "../secret.txt"})).await.is_err());
        assert!(call("source_read", json!({"source": "Notes", "path": "secret.txt"})).await.is_err());
        assert!(call("source_read", json!({"source": "Autre"})).await.is_err());
        // Aucun outil d'écriture n'est exposé.
        assert_eq!(reg.specs().iter().map(|s| s.name.clone()).collect::<Vec<_>>(), vec!["source_list", "source_read"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
