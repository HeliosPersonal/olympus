//! One Job: envelope, workspace, agent run, commit and uploads.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use olympus_app::agent::{
    execute::{ExecuteError, ExecutionPorts, execute_envelope},
    ports::{AgentApi, JobWorkspace, ResultRequest, WorkspaceError},
};
use olympus_domain::{
    agent_contract::{
        AdapterFailure, AgentResultBody, ConfigProblem, TaskEnvelope, validate_envelope,
    },
    artifacts::validation::validate_name,
    redact::{Redactor, SecretRegistry, Surface},
    workflow::{roles::Role, step_result::ArtifactRef},
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MAX_ENVELOPE_BYTES: u64 = 2 * 1024 * 1024;
const INPUT_BUNDLE: &str = "workspace.bundle";
const BUNDLE_MEDIA_TYPE: &str = "application/x-git-bundle";
pub(crate) const RESULT_NAME: &str = "agent-result.json";
pub(crate) const RESULT_MEDIA_TYPE: &str = "application/vnd.olympus.agent-result+json";
/// Where the inputs go inside the workspace; never committed.
const INPUTS_EXCLUDE: &str = ".olympus/";

#[derive(Debug, Clone)]
pub struct EntrypointSettings {
    pub envelope_path: PathBuf,
    pub workdir: PathBuf,
    pub termination_log: PathBuf,
}

pub struct JobPorts {
    /// Its `artifacts` is the same object as `api`.
    pub execution: ExecutionPorts,
    pub api: Arc<dyn AgentApi>,
    pub workspace: Arc<dyn JobWorkspace>,
    pub registry: Arc<SecretRegistry>,
}

/// What publishing the work of an attempt needs.
pub struct PublishPorts {
    pub api: Arc<dyn AgentApi>,
    pub workspace: Arc<dyn JobWorkspace>,
    pub redactor: Redactor,
    pub registry: Arc<SecretRegistry>,
}

/// The input bundle of an attempt whose changes are published.
pub(crate) fn publishable(env: &TaskEnvelope) -> Option<&ArtifactRef> {
    match env.role {
        Role::Developer | Role::Qa => env.workspace_bundle.as_ref(),
        _ => None,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error("the envelope cannot be read: {0}")]
    EnvelopeUnreadable(String),
    #[error("invalid envelope: {0:?}")]
    EnvelopeInvalid(Vec<ConfigProblem>),
    #[error("no agent API is configured")]
    NoAgentApi,
    /// Says nothing about the value.
    #[error("a mounted token is not usable")]
    Credential,
    #[error("download: {0}")]
    Download(String),
    #[error("git: {0}")]
    Git(String),
    #[error("head is {actual}, not {expected}")]
    HeadMismatch { expected: String, actual: String },
    #[error("upload: {0}")]
    Upload(String),
    #[error("i/o: {0}")]
    Io(String),
}

impl JobError {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Download(_) | Self::Git(_) | Self::Upload(_) | Self::Io(_) => 1,
            Self::EnvelopeUnreadable(_)
            | Self::EnvelopeInvalid(_)
            | Self::NoAgentApi
            | Self::Credential
            | Self::HeadMismatch { .. } => 13,
        }
    }
}

fn io_error(error: io::Error) -> JobError {
    JobError::Io(error.to_string())
}

fn git_error(error: WorkspaceError) -> JobError {
    match error {
        WorkspaceError::HeadMismatch { expected, actual } => {
            JobError::HeadMismatch { expected, actual }
        }
        other => JobError::Git(other.to_string()),
    }
}

fn exit_code(failure: &AdapterFailure) -> i32 {
    match failure {
        AdapterFailure::Execution(_) => 1,
        AdapterFailure::AuthExpired => 10,
        AdapterFailure::QuotaExhausted { .. } => 11,
        AdapterFailure::InvalidOutput(_) => 12,
        AdapterFailure::Configuration(_) => 13,
        AdapterFailure::Timeout => 14,
        AdapterFailure::TurnLimit => 15,
    }
}

/// Writes why the Job failed, for the control plane to read. Nothing else goes into it.
pub async fn write_termination(path: &Path, failure: &str, reset_at: Option<String>) {
    let message = json!({"failure": failure, "reset_at": reset_at}).to_string();
    let written = async {
        let mut file = tokio::fs::File::create(path).await?;
        file.write_all(message.as_bytes()).await?;
        file.flush().await
    };
    if let Err(error) = written.await {
        tracing::error!(%error, "cannot write the termination log");
    }
}

/// Logs why the Job cannot go on, writes the termination log and returns the exit code.
pub async fn report_error(log: &Path, redactor: &Redactor, error: &JobError) -> i32 {
    let detail = redactor.redact(Surface::Transcript, &error.to_string());
    tracing::error!(error = %detail, "the Job failed");
    let code = error.exit_code();
    let label = if code == 1 {
        "execution"
    } else {
        "configuration"
    };
    write_termination(log, label, None).await;
    code
}

/// Runs the Job and returns its exit code.
pub async fn run_job(settings: &EntrypointSettings, ports: &JobPorts) -> i32 {
    let ended = flow(settings, ports).await;
    finish(&settings.termination_log, &ports.execution.redactor, ended).await
}

/// The exit code of an ended command, after writing why it failed.
pub(crate) async fn finish(
    log: &Path,
    redactor: &Redactor,
    ended: Result<Option<AdapterFailure>, JobError>,
) -> i32 {
    let failure = match ended {
        Ok(None) => return 0,
        Ok(Some(failure)) => failure,
        Err(error) => return report_error(log, redactor, &error).await,
    };
    let detail = redactor.redact(Surface::Transcript, &failure.to_string());
    tracing::error!(failure = failure.label(), %detail, "the agent attempt failed");
    let reset_at = match &failure {
        AdapterFailure::QuotaExhausted { reset_at } => reset_at.map(|at| at.to_rfc3339()),
        _ => None,
    };
    write_termination(log, failure.label(), reset_at).await;
    exit_code(&failure)
}

/// Reads an envelope without validating it.
pub async fn read_envelope(path: &Path) -> Result<TaskEnvelope, JobError> {
    let unreadable = |error: String| JobError::EnvelopeUnreadable(error);
    let mut bytes = Vec::new();
    tokio::fs::File::open(path)
        .await
        .map_err(|e| unreadable(e.to_string()))?
        .take(MAX_ENVELOPE_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| unreadable(e.to_string()))?;
    if bytes.len() as u64 > MAX_ENVELOPE_BYTES {
        return Err(unreadable("it is over 2 MiB".to_owned()));
    }
    serde_json::from_slice(&bytes).map_err(|e| unreadable(e.to_string()))
}

/// Creates `<workdir>/repo` from the bundle at `start`, or empty without a bundle.
pub(crate) async fn prepare_repo(
    settings: &EntrypointSettings,
    api: &dyn AgentApi,
    workspace: &dyn JobWorkspace,
    env: &TaskEnvelope,
    repo: &Path,
    start: &str,
) -> Result<(), JobError> {
    tokio::fs::create_dir_all(&settings.workdir)
        .await
        .map_err(io_error)?;
    let Some(bundle) = &env.workspace_bundle else {
        return tokio::fs::create_dir_all(repo).await.map_err(io_error);
    };
    let downloaded = settings.workdir.join(INPUT_BUNDLE);
    api.download_input(bundle, &downloaded)
        .await
        .map_err(|e| JobError::Download(e.to_string()))?;
    let cloned = workspace.clone_bundle(&downloaded, repo, start).await;
    // The agent could change it, so the result is built from another download.
    tokio::fs::remove_file(&downloaded)
        .await
        .map_err(io_error)?;
    cloned.map_err(git_error)?;
    let info = repo.join(".git/info");
    tokio::fs::create_dir_all(&info).await.map_err(io_error)?;
    let mut exclude = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(info.join("exclude"))
        .await
        .map_err(io_error)?;
    exclude
        .write_all(format!("\n{INPUTS_EXCLUDE}\n").as_bytes())
        .await
        .map_err(io_error)?;
    exclude.flush().await.map_err(io_error)
}

pub(crate) async fn download_inputs(
    api: &dyn AgentApi,
    env: &TaskEnvelope,
    repo: &Path,
) -> Result<(), JobError> {
    if env.inputs.is_empty() {
        return Ok(());
    }
    let dir = repo.join(".olympus/inputs");
    // The repository is untrusted: a committed link would lead the download outside of it.
    for part in [repo.join(".olympus"), dir.clone()] {
        if tokio::fs::symlink_metadata(&part)
            .await
            .is_ok_and(|meta| meta.is_symlink())
        {
            return Err(JobError::Io(format!("{} is a link", part.display())));
        }
    }
    tokio::fs::create_dir_all(&dir).await.map_err(io_error)?;
    for input in &env.inputs {
        validate_name(&input.name)
            .map_err(|_| JobError::EnvelopeInvalid(vec![ConfigProblem::Invalid("inputs")]))?;
        let dest = dir.join(&input.name);
        match tokio::fs::remove_file(&dest).await {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(io_error(error)),
            _ => {}
        }
        api.download_input(input, &dest)
            .await
            .map_err(|e| JobError::Download(e.to_string()))?;
    }
    Ok(())
}

/// Commits what a developer or QA attempt changed and uploads it as a bundle. `Some` when the
/// work must not be published.
pub(crate) async fn upload_work(
    scratch: &Path,
    ports: &PublishPorts,
    env: &TaskEnvelope,
    bundle: &ArtifactRef,
    repo: &Path,
    start: &str,
) -> Result<Option<AdapterFailure>, JobError> {
    let message = ports.redactor.redact(
        Surface::Transcript,
        &format!("olympus: {} iteration {}", env.node_key, env.iteration),
    );
    let out = scratch.join("result.bundle");
    // The agent cannot know this name.
    let input = scratch.join(format!("result-input-{}.bundle", uuid::Uuid::now_v7()));
    ports
        .api
        .download_input(bundle, &input)
        .await
        .map_err(|e| JobError::Download(e.to_string()))?;
    let request = ResultRequest {
        input_bundle: &input,
        tree: repo,
        start,
        message: &message,
        registry: &ports.registry,
        out: &out,
    };
    let bundled = ports.workspace.bundle_result(request).await;
    tokio::fs::remove_file(&input).await.map_err(io_error)?;
    match bundled {
        Ok(None) => {}
        Ok(Some(_)) => {
            let bytes = tokio::fs::read(&out).await.map_err(io_error)?;
            upload(&*ports.api, "result.bundle", BUNDLE_MEDIA_TYPE, bytes).await?;
        }
        Err(error @ (WorkspaceError::Rejected(_) | WorkspaceError::TooLarge(_))) => {
            let message = ports
                .redactor
                .redact(Surface::Transcript, &error.to_string());
            return Ok(Some(AdapterFailure::InvalidOutput(message)));
        }
        Err(error) => return Err(git_error(error)),
    }
    Ok(None)
}

pub(crate) async fn upload(
    api: &dyn AgentApi,
    name: &str,
    media_type: &str,
    bytes: Vec<u8>,
) -> Result<(), JobError> {
    api.put(name, media_type, bytes)
        .await
        .map(|_| ())
        .map_err(|e| JobError::Upload(e.to_string()))
}

/// `Some` when the attempt failed. No result or bundle is uploaded then, but produced files
/// stored before a refused bundle stay, so callers must go by the exit code.
async fn flow(
    settings: &EntrypointSettings,
    ports: &JobPorts,
) -> Result<Option<AdapterFailure>, JobError> {
    let env = read_envelope(&settings.envelope_path).await?;
    validate_envelope(&env, ports.execution.clock.now()).map_err(JobError::EnvelopeInvalid)?;
    let repo = settings.workdir.join("repo");
    let start = env.resume_sha.as_deref().unwrap_or(&env.source_revision);
    prepare_repo(settings, &*ports.api, &*ports.workspace, &env, &repo, start).await?;
    download_inputs(&*ports.api, &env, &repo).await?;
    let report = execute_envelope(&ports.execution, &env, &repo)
        .await
        .map_err(|error| match error {
            ExecuteError::Invalid(problems) => JobError::EnvelopeInvalid(problems),
            ExecuteError::Artifacts(error) => JobError::Upload(error.to_string()),
        })?;
    let body: AgentResultBody = match report.outcome.result {
        Ok(body) => body,
        Err(failure) => return Ok(Some(failure)),
    };
    let publish = PublishPorts {
        api: ports.api.clone(),
        workspace: ports.workspace.clone(),
        redactor: ports.execution.redactor.clone(),
        registry: ports.registry.clone(),
    };
    if let Some(bundle) = publishable(&env)
        && let Some(failure) =
            upload_work(&settings.workdir, &publish, &env, bundle, &repo, start).await?
    {
        return Ok(Some(failure));
    }
    let result = serde_json::to_vec(&body).map_err(|e| JobError::Upload(e.to_string()))?;
    upload(&*ports.api, RESULT_NAME, RESULT_MEDIA_TYPE, result).await?;
    Ok(None)
}
