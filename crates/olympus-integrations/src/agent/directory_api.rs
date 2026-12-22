//! The agent API on a directory: `inputs/<artifact id>` in, `outputs/<name>` out.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use olympus_app::agent::ports::{AgentApi, ArtifactSinkError, AttemptArtifacts};
use olympus_domain::{
    artifacts::validation::validate_name, ids::ArtifactId, workflow::step_result::ArtifactRef,
};
use tokio::io::AsyncWriteExt;

pub struct DirectoryAgentApi {
    pub dir: PathBuf,
}

fn adapter(error: std::io::Error) -> ArtifactSinkError {
    ArtifactSinkError::Adapter(Box::new(error))
}

#[async_trait]
impl AttemptArtifacts for DirectoryAgentApi {
    async fn put(
        &self,
        name: &str,
        _media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<ArtifactRef, ArtifactSinkError> {
        validate_name(name).map_err(|error| ArtifactSinkError::Invalid(error.to_string()))?;
        let outputs = self.dir.join("outputs");
        tokio::fs::create_dir_all(&outputs).await.map_err(adapter)?;
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(outputs.join(name))
            .await
            .map_err(adapter)?;
        file.write_all(&bytes).await.map_err(adapter)?;
        file.flush().await.map_err(adapter)?;
        Ok(ArtifactRef {
            artifact_id: ArtifactId(uuid::Uuid::now_v7()),
            name: name.to_owned(),
        })
    }
}

#[async_trait]
impl AgentApi for DirectoryAgentApi {
    async fn download_input(
        &self,
        artifact: &ArtifactRef,
        dest: &Path,
    ) -> Result<(), ArtifactSinkError> {
        let source = self
            .dir
            .join("inputs")
            .join(artifact.artifact_id.to_string());
        tokio::fs::copy(source, dest).await.map_err(adapter)?;
        Ok(())
    }
}
