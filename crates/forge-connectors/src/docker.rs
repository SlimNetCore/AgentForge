//! Sandbox d'exécution : conteneur Docker éphémère (sans réseau, mémoire bornée, supprimé après usage).

use std::path::PathBuf;
use std::time::Duration;

use bollard::models::{ContainerCreateBody, HostConfig};
use bollard::query_parameters::{LogsOptionsBuilder, RemoveContainerOptionsBuilder};
use bollard::Docker;
use futures_util::StreamExt;

use crate::error::{ConnectorError, ConnectorResult};

#[derive(Debug, Clone)]
pub struct SandboxSpec {
    /// Image déjà présente localement (ex. `rust:1`).
    pub image: String,
    pub cmd: Vec<String>,
    /// Dossier monté en lecture/écriture dans `/workspace`.
    pub workspace: PathBuf,
    pub timeout: Duration,
    pub memory_mb: i64,
    /// Réseau désactivé par défaut ; à activer seulement pour télécharger des dépendances.
    pub network: bool,
}

#[derive(Debug, Clone)]
pub struct SandboxResult {
    pub exit_code: i64,
    pub output: String,
    pub timed_out: bool,
}

pub struct DockerSandbox {
    docker: Docker,
}

impl DockerSandbox {
    pub fn connect() -> ConnectorResult<Self> {
        Ok(Self { docker: Docker::connect_with_local_defaults()? })
    }

    pub async fn run(&self, spec: &SandboxSpec) -> ConnectorResult<SandboxResult> {
        let host = spec
            .workspace
            .to_str()
            .ok_or_else(|| ConnectorError::Sandbox("workspace path is not valid UTF-8".into()))?;
        let config = ContainerCreateBody {
            image: Some(spec.image.clone()),
            cmd: Some(spec.cmd.clone()),
            working_dir: Some("/workspace".into()),
            host_config: Some(HostConfig {
                binds: Some(vec![format!("{host}:/workspace")]),
                memory: Some(spec.memory_mb * 1024 * 1024),
                pids_limit: Some(512),
                network_mode: (!spec.network).then(|| "none".to_owned()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let id = self.docker.create_container(None, config).await?.id;

        let result = self.run_started(&id, spec).await;

        // Nettoyage systématique, même en cas d'erreur.
        let rm = RemoveContainerOptionsBuilder::default().force(true).build();
        if let Err(e) = self.docker.remove_container(&id, Some(rm)).await {
            tracing::warn!(container = %id, error = %e, "failed to remove sandbox container");
        }
        result
    }

    async fn run_started(&self, id: &str, spec: &SandboxSpec) -> ConnectorResult<SandboxResult> {
        self.docker.start_container(id, None).await?;

        let wait = async {
            let mut stream = self.docker.wait_container(id, None);
            let mut code = 0;
            while let Some(item) = stream.next().await {
                match item {
                    Ok(r) => code = r.status_code,
                    // Un code de sortie non nul est remonté comme erreur par bollard.
                    Err(bollard::errors::Error::DockerContainerWaitError { code: c, .. }) => code = c,
                    Err(e) => return Err(ConnectorError::from(e)),
                }
            }
            Ok(code)
        };
        let (exit_code, timed_out) = match tokio::time::timeout(spec.timeout, wait).await {
            Ok(code) => (code?, false),
            Err(_) => {
                if let Err(e) = self.docker.kill_container(id, None).await {
                    tracing::warn!(container = %id, error = %e, "failed to kill timed-out container");
                }
                (-1, true)
            }
        };

        let opts = LogsOptionsBuilder::default().stdout(true).stderr(true).build();
        let mut logs = self.docker.logs(id, Some(opts));
        let mut output = String::new();
        while let Some(chunk) = logs.next().await {
            output.push_str(&chunk?.to_string());
        }
        Ok(SandboxResult { exit_code, output, timed_out })
    }
}
