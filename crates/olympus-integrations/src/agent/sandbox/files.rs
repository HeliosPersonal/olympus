//! The sandbox as the container without the workspace uses it.

use std::{io, path::Path, path::PathBuf, time::Duration};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use olympus_app::agent::ports::{SandboxControl, WorkspaceError, WorkspaceFiles};
use olympus_domain::agent_contract::{AdapterFailure, SandboxReply, SandboxRequest};
use tokio::net::UnixStream;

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

#[async_trait]
impl SandboxControl for SandboxFiles {
    async fn ready(&self, limit: Duration) -> Result<(), AdapterFailure> {
        let listening = async {
            while UnixStream::connect(&self.socket).await.is_err() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::time::timeout(limit, listening)
            .await
            .map_err(|_| AdapterFailure::Execution("the sandbox does not listen".to_owned()))
    }

    async fn quiesce(&self) -> Result<(), AdapterFailure> {
        match client::call(&self.socket, &SandboxRequest::Quiesce, LIMIT).await? {
            SandboxReply::Done => Ok(()),
            _ => Err(AdapterFailure::Execution(
                "the sandbox did not stop".to_owned(),
            )),
        }
    }
}
