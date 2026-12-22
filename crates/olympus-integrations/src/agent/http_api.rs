//! The agent API over HTTP: the two routes of the control plane that a Job may call.

use std::{path::Path, time::Duration};

use async_trait::async_trait;
use olympus_app::agent::ports::{AgentApi, ArtifactSinkError, AttemptArtifacts};
use olympus_domain::{
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId},
    workflow::step_result::ArtifactRef,
};
use reqwest::{
    Client, Request, RequestBuilder, Response, StatusCode,
    header::{ETAG, HeaderValue, RETRY_AFTER},
    redirect::Policy,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

const CONNECT_LIMIT: Duration = Duration::from_secs(10);
const TOTAL_LIMIT: Duration = Duration::from_secs(600);
const RETRY_SECONDS: [u64; 7] = [1, 2, 4, 8, 16, 30, 30];
/// The longest `Retry-After` that is waited for.
const MAX_RETRY_AFTER: u64 = 60;

/// The attempt that the token belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptScope {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: StepId,
    pub attempt_id: AttemptId,
}

/// Has no `Debug`, because it holds the token.
pub struct HttpAgentApi {
    http: Client,
    base_url: String,
    token: String,
    scope: AttemptScope,
    retry_delays: Vec<Duration>,
}

/// Why a call failed. Holds nothing that was sent.
#[derive(Debug, thiserror::Error)]
enum CallError {
    #[error("no answer: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("status {status} {code}")]
    Status { status: u16, code: String },
    #[error("the answer is not readable")]
    Unreadable,
    #[error("the answer has no SHA-256")]
    NoDigest,
    #[error("the content does not have the announced SHA-256")]
    Changed,
    #[error("the downloaded file: {0}")]
    File(#[from] std::io::Error),
}

impl From<CallError> for ArtifactSinkError {
    fn from(error: CallError) -> Self {
        Self::Adapter(Box::new(error))
    }
}

/// Everything but the unreserved characters of RFC 3986 escaped.
fn percent_encoded(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'~' | b'-' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The wait that the server asks for, when it is not too long.
fn retry_after(response: &Response) -> Option<Duration> {
    let seconds = response.headers().get(RETRY_AFTER)?.to_str().ok()?;
    let seconds = seconds.parse().ok().filter(|s| *s <= MAX_RETRY_AFTER)?;
    Some(Duration::from_secs(seconds))
}

/// `error.code` of the answer, one word such as `artifact_not_found`.
async fn error_code(response: Response) -> String {
    let body: Value = response.json().await.unwrap_or_default();
    body["error"]["code"]
        .as_str()
        .filter(|code| {
            code.len() <= 64
                && code
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
        .unwrap_or("unknown")
        .to_owned()
}

async fn refused(response: Response) -> CallError {
    CallError::Status {
        status: response.status().as_u16(),
        code: error_code(response).await,
    }
}

impl HttpAgentApi {
    pub fn new(base_url: &str, token: String, scope: AttemptScope) -> Result<Self, reqwest::Error> {
        let http = Client::builder()
            .no_proxy()
            // A redirect could take the token elsewhere.
            .redirect(Policy::none())
            .connect_timeout(CONNECT_LIMIT)
            .timeout(TOTAL_LIMIT)
            .build()?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            token,
            scope,
            retry_delays: RETRY_SECONDS.map(Duration::from_secs).to_vec(),
        })
    }

    /// Replaces the waits between the tries of a call.
    pub fn with_retry_delays(mut self, delays: Vec<Duration>) -> Self {
        self.retry_delays = delays;
        self
    }

    /// Repeats a call only when it did not reach the API or the API turned it away.
    async fn call(&self, request: RequestBuilder) -> Result<Response, CallError> {
        let request = request.bearer_auth(&self.token).build()?;
        let mut delays = self.retry_delays.iter();
        loop {
            let again: Request = request.try_clone().ok_or(CallError::Unreadable)?;
            let result = self.http.execute(again).await;
            let wait = match &result {
                Err(error) if error.is_connect() => None,
                Ok(response) if response.status() == StatusCode::TOO_MANY_REQUESTS => {
                    retry_after(response)
                }
                _ => return Ok(result?),
            };
            let Some(delay) = delays.next() else {
                return Ok(result?);
            };
            tokio::time::sleep(wait.map_or(*delay, |wait| wait.max(*delay))).await;
        }
    }

    /// Streams the content into a new file.
    async fn download(&self, artifact: ArtifactId, dest: &Path) -> Result<(), CallError> {
        let url = format!(
            "{}/api/v1/agent/attempts/{}/inputs/{artifact}",
            self.base_url, self.scope.attempt_id
        );
        let response = self.call(self.http.get(url)).await?;
        if response.status() != StatusCode::OK {
            return Err(refused(response).await);
        }
        let digest = response
            .headers()
            .get(ETAG)
            .and_then(|etag| etag.to_str().ok())
            .and_then(|etag| etag.strip_prefix("\"sha256-")?.strip_suffix('"'))
            .ok_or(CallError::NoDigest)?
            .to_owned();
        let file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .await?;
        let written = write_checked(response, file, &digest).await;
        if written.is_err() {
            // The error of the download is the one to report.
            tokio::fs::remove_file(dest).await.ok();
        }
        written
    }
}

async fn write_checked(
    mut response: Response,
    mut file: tokio::fs::File,
    digest: &str,
) -> Result<(), CallError> {
    let mut hash = Sha256::new();
    while let Some(chunk) = response.chunk().await? {
        hash.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    if hex::encode(hash.finalize()) == digest {
        Ok(())
    } else {
        Err(CallError::Changed)
    }
}

#[async_trait]
impl AttemptArtifacts for HttpAgentApi {
    async fn put(
        &self,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<ArtifactRef, ArtifactSinkError> {
        // The agent chooses it, so it may be no header value at all.
        let media_type = HeaderValue::from_str(media_type)
            .map_err(|_| ArtifactSinkError::Invalid("invalid_media_type".to_owned()))?;
        let scope = &self.scope;
        let url = format!(
            "{}/api/v1/projects/{}/artifacts",
            self.base_url, scope.project_id
        );
        let request = self
            .http
            .post(url)
            .header("x-olympus-run-id", scope.run_id.to_string())
            .header("x-olympus-step-id", scope.step_id.to_string())
            .header("x-olympus-attempt-id", scope.attempt_id.to_string())
            .header("x-olympus-artifact-name", percent_encoded(name))
            .header("x-olympus-media-type", media_type)
            .header("x-olympus-sha256", hex::encode(Sha256::digest(&bytes)))
            .body(bytes);
        let response = self.call(request).await?;
        match response.status() {
            StatusCode::CREATED => {}
            StatusCode::PAYLOAD_TOO_LARGE | StatusCode::UNPROCESSABLE_ENTITY => {
                return Err(ArtifactSinkError::Invalid(error_code(response).await));
            }
            _ => return Err(refused(response).await.into()),
        }
        let body: Value = response.json().await.map_err(CallError::from)?;
        let artifact = &body["artifact"];
        let id = artifact["id"].as_str().and_then(|id| id.parse().ok());
        let (Some(artifact_id), Some(name)) = (id, artifact["name"].as_str()) else {
            return Err(CallError::Unreadable.into());
        };
        Ok(ArtifactRef {
            artifact_id,
            name: name.to_owned(),
        })
    }
}

#[async_trait]
impl AgentApi for HttpAgentApi {
    async fn download_input(
        &self,
        artifact: &ArtifactRef,
        dest: &Path,
    ) -> Result<(), ArtifactSinkError> {
        Ok(self.download(artifact.artifact_id, dest).await?)
    }
}
