//! The steps of a check Job that hold the attempt token: fetching the bundle and uploading the
//! report. Neither runs anything of the repository.

use std::path::Path;

use olympus_app::agent::ports::AgentApi;
use olympus_domain::evidence::CheckSpec;
use tokio::io::AsyncReadExt;

use crate::job::JobError;

const MAX_SPEC_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REPORT_BYTES: u64 = 8 * 1024 * 1024;
const REPORT_NAME: &str = "check-report.json";
const REPORT_MEDIA_TYPE: &str = "application/vnd.olympus.check-report+json";

fn io_error(error: std::io::Error) -> JobError {
    JobError::Io(error.to_string())
}

async fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>, JobError> {
    let mut bytes = Vec::new();
    let file = tokio::fs::File::open(path).await.map_err(io_error)?;
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(io_error)?;
    if bytes.len() as u64 > max {
        return Err(JobError::Io(format!("{} is too large", path.display())));
    }
    Ok(bytes)
}

pub async fn read_check_spec(path: &Path) -> Result<CheckSpec, JobError> {
    let unreadable = |error: String| JobError::EnvelopeUnreadable(error);
    let bytes = read_capped(path, MAX_SPEC_BYTES)
        .await
        .map_err(|error| unreadable(error.to_string()))?;
    serde_json::from_slice(&bytes).map_err(|error| unreadable(error.to_string()))
}

/// Downloads the bundle of the commit to `<workdir>/input.bundle`.
pub async fn fetch_bundle(
    api: &dyn AgentApi,
    spec: &CheckSpec,
    workdir: &Path,
) -> Result<(), JobError> {
    api.download_input(&spec.bundle, &workdir.join("input.bundle"))
        .await
        .map_err(|error| JobError::Download(error.to_string()))
}

/// Uploads `<workdir>/report/check-report.json`. Candidate code wrote into the workspace, so
/// a link there is refused: it could name a file of this container.
pub async fn upload_report(api: &dyn AgentApi, workdir: &Path) -> Result<(), JobError> {
    let directory = workdir.join("report");
    let file = directory.join(REPORT_NAME);
    let kind = async |path: &Path| tokio::fs::symlink_metadata(path).await.map_err(io_error);
    if !kind(&directory).await?.is_dir() || !kind(&file).await?.is_file() {
        return Err(JobError::Io("the report is not a regular file".to_owned()));
    }
    let bytes = read_capped(&file, MAX_REPORT_BYTES).await?;
    api.put(REPORT_NAME, REPORT_MEDIA_TYPE, bytes)
        .await
        .map(|_| ())
        .map_err(|error| JobError::Upload(error.to_string()))
}
