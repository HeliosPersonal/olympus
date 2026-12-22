//! Reads produced files without leaving the workspace.

use std::{io::ErrorKind, path::Path};

use async_trait::async_trait;
use olympus_app::agent::ports::{WorkspaceError, WorkspaceFiles};
use tokio::io::AsyncReadExt;

pub struct FsWorkspaceFiles;

#[async_trait]
impl WorkspaceFiles for FsWorkspaceFiles {
    async fn read(
        &self,
        workdir: &Path,
        relative: &str,
        max_bytes: u64,
    ) -> Result<Vec<u8>, WorkspaceError> {
        let missing = |error: std::io::Error| match error.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => {
                WorkspaceError::Missing(relative.to_owned())
            }
            _ => WorkspaceError::Io(error),
        };
        let root = tokio::fs::canonicalize(workdir).await?;
        let path = tokio::fs::canonicalize(root.join(relative))
            .await
            .map_err(missing)?;
        if !path.starts_with(&root) {
            return Err(WorkspaceError::Escape(relative.to_owned()));
        }
        // Opening a named pipe would block.
        if !tokio::fs::metadata(&path).await.map_err(missing)?.is_file() {
            return Err(WorkspaceError::Missing(relative.to_owned()));
        }
        let mut content = Vec::new();
        tokio::fs::File::open(&path)
            .await?
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut content)
            .await?;
        if content.len() as u64 > max_bytes {
            return Err(WorkspaceError::TooLarge(relative.to_owned()));
        }
        Ok(content)
    }
}
