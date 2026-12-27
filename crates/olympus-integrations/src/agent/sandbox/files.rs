//! Reads produced files through the sandbox, for a container without the workspace.

use std::{io, path::Path, path::PathBuf, time::Duration};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use olympus_app::agent::ports::{WorkspaceError, WorkspaceFiles};
use olympus_domain::agent_contract::{SandboxReply, SandboxRequest};

use super::client;

const LIMIT: Duration = Duration::from_secs(60);

pub struct SandboxFiles {
    pub socket: PathBuf,
}

#[async_trait]
impl WorkspaceFiles for SandboxFiles {
    async fn read(
        &self,
        _workdir: &Path,
        relative: &str,
        max_bytes: u64,
    ) -> Result<Vec<u8>, WorkspaceError> {
        let request = SandboxRequest::ReadBytes {
            path: relative.to_owned(),
            max: max_bytes,
        };
        let broken = |what: String| WorkspaceError::Io(io::Error::other(what));
        match client::call(&self.socket, &request, LIMIT)
            .await
            .map_err(|error| broken(error.to_string()))?
        {
            SandboxReply::Bytes { base64 } => {
                let content = STANDARD
                    .decode(base64)
                    .map_err(|error| broken(error.to_string()))?;
                if content.len() as u64 > max_bytes {
                    return Err(WorkspaceError::TooLarge(relative.to_owned()));
                }
                Ok(content)
            }
            SandboxReply::Refused { reason } => Err(WorkspaceError::Rejected(reason)),
            _ => Err(broken("the sandbox sent another reply".to_owned())),
        }
    }
}
