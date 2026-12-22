//! The provider token that Kubernetes mounts into the Job.

use std::path::Path;

use olympus_domain::redact::SecretRegistry;
use tokio::io::AsyncReadExt;

use crate::job::JobError;

const FILE: &str = "oauth-token";
const MAX_BYTES: u64 = 4_096;

/// Reads `<dir>/oauth-token` and registers its value for redaction. `None` without the file.
pub async fn oauth_token(
    dir: &Path,
    registry: &SecretRegistry,
) -> Result<Option<String>, JobError> {
    // Follows the links of a Kubernetes mount.
    let file = match tokio::fs::File::open(dir.join(FILE)).await {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(JobError::Io(error.to_string())),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| JobError::Io(error.to_string()))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(JobError::Credential);
    }
    let text = String::from_utf8(bytes).map_err(|_| JobError::Credential)?;
    let token = text.trim();
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(JobError::Credential);
    }
    registry.register("credential", token);
    // The registry ignores a value that is too short, which would then never be redacted.
    if !registry.found_in(token.as_bytes()) {
        return Err(JobError::Credential);
    }
    Ok(Some(token.to_owned()))
}
