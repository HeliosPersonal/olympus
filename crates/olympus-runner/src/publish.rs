//! The last container of an isolated agent Job: it uploads the work and the result. It never
//! holds the provider credential.

use std::{
    io,
    path::{Path, PathBuf},
};

use olympus_domain::agent_contract::{AdapterFailure, AgentResultBody};
use tokio::io::AsyncReadExt;

use crate::job::{
    EntrypointSettings, JobError, PublishPorts, RESULT_MEDIA_TYPE, RESULT_NAME, finish,
    publishable, read_envelope, upload, upload_work,
};

const MAX_RESULT_BYTES: u64 = 8 * 1024 * 1024;

pub struct PublishSettings {
    pub job: EntrypointSettings,
    pub outbox: PathBuf,
    /// A directory that the sandbox cannot reach: a change to the result repository could run
    /// commands in this container.
    pub scratch: PathBuf,
}

fn io_error(error: io::Error) -> JobError {
    JobError::Io(error.to_string())
}

/// Publishes the outbox and returns the exit code.
pub async fn run_publish(settings: &PublishSettings, ports: &PublishPorts) -> i32 {
    let log = &settings.job.termination_log;
    finish(log, &ports.redactor, publish(settings, ports).await).await
}

/// The outbox file, which must be a regular file of at most 8 MiB.
async fn read_outbox(path: &Path) -> Result<Vec<u8>, JobError> {
    let meta = tokio::fs::symlink_metadata(path).await.map_err(io_error)?;
    if !meta.is_file() {
        return Err(JobError::Io("the result is not a file".to_owned()));
    }
    let mut bytes = Vec::new();
    tokio::fs::File::open(path)
        .await
        .map_err(io_error)?
        .take(MAX_RESULT_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(io_error)?;
    if bytes.len() as u64 > MAX_RESULT_BYTES {
        return Err(JobError::Io("the result is over 8 MiB".to_owned()));
    }
    Ok(bytes)
}

async fn publish(
    settings: &PublishSettings,
    ports: &PublishPorts,
) -> Result<Option<AdapterFailure>, JobError> {
    let env = read_envelope(&settings.job.envelope_path).await?;
    let result = read_outbox(&settings.outbox.join(RESULT_NAME)).await?;
    serde_json::from_slice::<AgentResultBody>(&result)
        .map_err(|_| JobError::Io("the result cannot be read".to_owned()))?;
    if let Some(bundle) = publishable(&env) {
        let repo = settings.job.workdir.join("repo");
        let start = env.resume_sha.as_deref().unwrap_or(&env.source_revision);
        tokio::fs::create_dir_all(&settings.scratch)
            .await
            .map_err(io_error)?;
        let uploaded = upload_work(&settings.scratch, ports, &env, bundle, &repo, start).await;
        tokio::fs::remove_dir_all(&settings.scratch).await.ok();
        if let Some(failure) = uploaded? {
            return Ok(Some(failure));
        }
    }
    upload(&*ports.api, RESULT_NAME, RESULT_MEDIA_TYPE, result).await?;
    Ok(None)
}
