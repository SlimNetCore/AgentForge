//! Opérations Git locales via libgit2. Les appels sont bloquants : exécutés via `spawn_blocking`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use git2::{Cred, FetchOptions, IndexAddOption, PushOptions, RemoteCallbacks, Repository, Signature};

use crate::error::{ConnectorError, ConnectorResult};

#[derive(Debug, Clone)]
pub struct LocalGit {
    path: PathBuf,
}

async fn blocking<T, F>(f: F) -> ConnectorResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> ConnectorResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|e| ConnectorError::Join(e.to_string()))?
}

fn callbacks(token: Option<String>) -> RemoteCallbacks<'static> {
    let mut cb = RemoteCallbacks::new();
    if let Some(t) = token {
        // GitLab : utilisateur `oauth2` ; GitHub accepte n'importe quel utilisateur avec un PAT.
        cb.credentials(move |_, _, _| Cred::userpass_plaintext("oauth2", &t));
    }
    cb
}

impl LocalGit {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn clone_repo(url: &str, dest: &Path, token: Option<&str>) -> ConnectorResult<Self> {
        let (url, dest_buf, token) = (url.to_owned(), dest.to_owned(), token.map(str::to_owned));
        let d = dest_buf.clone();
        blocking(move || {
            let mut fo = FetchOptions::new();
            fo.remote_callbacks(callbacks(token));
            git2::build::RepoBuilder::new().fetch_options(fo).clone(&url, &d)?;
            Ok(())
        })
        .await?;
        Ok(Self { path: dest_buf })
    }

    /// Remet le clone au niveau du serveur : récupère `origin` et aligne la branche courante dessus.
    /// Les modifications locales sont abandonnées : à réserver à un clone que l'application gère seule.
    pub async fn update(&self, token: Option<&str>) -> ConnectorResult<()> {
        let (p, token) = (self.path.clone(), token.map(str::to_owned));
        blocking(move || {
            let repo = Repository::open(&p)?;
            let branch = repo.head()?.shorthand().unwrap_or("HEAD").to_owned();
            let mut fo = FetchOptions::new();
            fo.remote_callbacks(callbacks(token));
            repo.find_remote("origin")?.fetch(&[] as &[&str], Some(&mut fo), None)?;
            let target = repo.revparse_single(&format!("refs/remotes/origin/{branch}"))?;
            repo.reset(&target, git2::ResetType::Hard, None)?;
            Ok(())
        })
        .await
    }

    pub async fn init(path: &Path) -> ConnectorResult<Self> {
        let p = path.to_owned();
        let p2 = p.clone();
        blocking(move || Repository::init(&p2).map(|_| ()).map_err(Into::into)).await?;
        Ok(Self { path: p })
    }

    pub async fn add_remote(&self, name: &str, url: &str) -> ConnectorResult<()> {
        let (p, name, url) = (self.path.clone(), name.to_owned(), url.to_owned());
        blocking(move || Repository::open(&p)?.remote(&name, &url).map(|_| ()).map_err(Into::into)).await
    }

    pub async fn current_branch(&self) -> ConnectorResult<String> {
        let p = self.path.clone();
        blocking(move || {
            let repo = Repository::open(&p)?;
            let head = repo.head()?;
            Ok(head.shorthand().unwrap_or("HEAD").to_owned())
        })
        .await
    }

    /// Crée la branche depuis HEAD et la sélectionne.
    pub async fn create_branch(&self, name: &str) -> ConnectorResult<()> {
        let (p, name) = (self.path.clone(), name.to_owned());
        blocking(move || {
            let repo = Repository::open(&p)?;
            let commit = repo.head()?.peel_to_commit()?;
            repo.branch(&name, &commit, false)?;
            repo.set_head(&format!("refs/heads/{name}"))?;
            repo.checkout_head(None)?;
            Ok(())
        })
        .await
    }

    /// Ajoute tous les changements et commit ; renvoie le SHA. Erreur si rien à committer.
    pub async fn commit_all(&self, message: &str, author: &str, email: &str) -> ConnectorResult<String> {
        let (p, msg, author, email) = (self.path.clone(), message.to_owned(), author.to_owned(), email.to_owned());
        blocking(move || {
            let repo = Repository::open(&p)?;
            let mut index = repo.index()?;
            index.add_all(["*"].iter(), IndexAddOption::DEFAULT, None)?;
            index.write()?;
            let tree = repo.find_tree(index.write_tree()?)?;
            let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
            if parent.as_ref().is_some_and(|c| c.tree_id() == tree.id()) {
                return Err(ConnectorError::GitOp("nothing to commit".into()));
            }
            let sig = Signature::now(&author, &email)?;
            let parents: Vec<&git2::Commit> = parent.iter().collect();
            let oid = repo.commit(Some("HEAD"), &sig, &sig, &msg, &tree, &parents)?;
            Ok(oid.to_string())
        })
        .await
    }

    /// Pousse la branche vers `origin` ; signale les références rejetées par le serveur.
    pub async fn push(&self, branch: &str, token: Option<&str>) -> ConnectorResult<()> {
        let (p, branch, token) = (self.path.clone(), branch.to_owned(), token.map(str::to_owned));
        blocking(move || {
            let repo = Repository::open(&p)?;
            let mut remote = repo.find_remote("origin")?;
            let rejected: Arc<Mutex<Vec<String>>> = Arc::default();
            let sink = rejected.clone();
            let mut cb = callbacks(token);
            cb.push_update_reference(move |name, status| {
                if let (Some(msg), Ok(mut v)) = (status, sink.lock()) {
                    v.push(format!("{name}: {msg}"));
                }
                Ok(())
            });
            let mut opts = PushOptions::new();
            opts.remote_callbacks(cb);
            remote.push(&[format!("refs/heads/{branch}:refs/heads/{branch}")], Some(&mut opts))?;
            let errs = rejected.lock().map(|v| v.clone()).unwrap_or_default();
            if errs.is_empty() { Ok(()) } else { Err(ConnectorError::GitOp(format!("push rejected: {}", errs.join("; ")))) }
        })
        .await
    }
}
