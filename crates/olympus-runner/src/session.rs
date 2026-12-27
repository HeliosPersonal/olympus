//! The container that holds the provider credential: it runs the CLI, which reaches the
//! workspace only through the sandbox.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use olympus_app::agent::execute::{ExecuteError, ExecutionPorts, execute_envelope};
use olympus_domain::agent_contract::{AdapterFailure, SandboxReply, SandboxRequest};
use olympus_integrations::agent::sandbox::client;
use serde_json::json;
use tokio::{io::AsyncWriteExt, net::UnixStream};

use crate::job::{EntrypointSettings, JobError, RESULT_NAME, finish, read_envelope};

/// The sandbox starts just before this container and may not listen yet.
const SANDBOX_WAIT: Duration = Duration::from_secs(60);
const QUIESCE_LIMIT: Duration = Duration::from_secs(60);

pub struct SessionSettings {
    pub job: EntrypointSettings,
    pub socket: PathBuf,
    pub outbox: PathBuf,
}

/// Writes the MCP configuration that makes the CLI start `runner mcp`.
pub async fn write_mcp_config(
    config: &Path,
    runner: &Path,
    socket: &Path,
    envelope: &Path,
    credentials: &Path,
) -> Result<(), JobError> {
    let body = json!({"mcpServers": {"olympus": {
        "type": "stdio",
        "command": runner,
        "args": [
            "mcp",
            "--socket", socket,
            "--envelope", envelope,
            "--credentials", credentials,
        ],
    }}});
    if let Some(dir) = config.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(io_error)?;
    }
    tokio::fs::write(config, body.to_string())
        .await
        .map_err(io_error)
}

fn io_error(error: io::Error) -> JobError {
    JobError::Io(error.to_string())
}

/// Runs the agent, leaves its result in the outbox and returns the exit code.
pub async fn run_session(settings: &SessionSettings, ports: &ExecutionPorts) -> i32 {
    let log = &settings.job.termination_log;
    finish(log, &ports.redactor, session(settings, ports).await).await
}

async fn wait_for_sandbox(socket: &Path) -> Result<(), JobError> {
    let listening = async {
        while UnixStream::connect(socket).await.is_err() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(SANDBOX_WAIT, listening)
        .await
        .map_err(|_| JobError::Io("the sandbox does not listen".to_owned()))
}

async fn session(
    settings: &SessionSettings,
    ports: &ExecutionPorts,
) -> Result<Option<AdapterFailure>, JobError> {
    let env = read_envelope(&settings.job.envelope_path).await?;
    wait_for_sandbox(&settings.socket).await?;
    let repo = settings.job.workdir.join("repo");
    let report = execute_envelope(ports, &env, &repo)
        .await
        .map_err(|error| match error {
            ExecuteError::Invalid(problems) => JobError::EnvelopeInvalid(problems),
            ExecuteError::Artifacts(error) => JobError::Upload(error.to_string()),
        })?;
    let body = match report.outcome.result {
        Ok(body) => body,
        Err(failure) => return Ok(Some(failure)),
    };
    let body = serde_json::to_vec(&body).map_err(|e| JobError::Io(e.to_string()))?;
    write_outbox(&settings.outbox, &body).await?;
    // Nothing that the agent started may change the workspace while it is published.
    match client::call(&settings.socket, &SandboxRequest::Quiesce, QUIESCE_LIMIT).await {
        Ok(SandboxReply::Done) => Ok(None),
        Ok(_) => Ok(Some(AdapterFailure::Execution(
            "the sandbox did not stop".to_owned(),
        ))),
        Err(failure) => Ok(Some(failure)),
    }
}

/// The file appears complete or not at all.
async fn write_outbox(outbox: &Path, body: &[u8]) -> Result<(), JobError> {
    let partial = outbox.join(format!("{RESULT_NAME}.partial"));
    let mut file = tokio::fs::File::create(&partial).await.map_err(io_error)?;
    file.write_all(body).await.map_err(io_error)?;
    file.sync_all().await.map_err(io_error)?;
    tokio::fs::rename(&partial, outbox.join(RESULT_NAME))
        .await
        .map_err(io_error)
}
