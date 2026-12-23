//! Artifacts that a step stores for its Job and reads back.

use bytes::Bytes;
use futures::StreamExt;
use olympus_domain::{
    delivery::ContentDigest, ids::ArtifactId, workflow::step_result::ArtifactRef,
};

use super::{DeliverySteps, step::actor};
use crate::{
    artifacts::{self, ArtifactError, NewArtifact, store::PutLimits},
    execution::Claim,
};

/// Why an artifact was not read.
#[derive(Debug, thiserror::Error)]
pub(super) enum ReadError {
    /// The artifact is over the limit, gone or not what was stored.
    #[error("the artifact cannot be trusted")]
    Untrusted,
    #[error(transparent)]
    Store(ArtifactError),
    #[error(transparent)]
    Stream(std::io::Error),
}

fn read_error(cause: ArtifactError) -> ReadError {
    match cause {
        ArtifactError::ChecksumMismatch | ArtifactError::NotFound | ArtifactError::Gone => {
            ReadError::Untrusted
        }
        cause => ReadError::Store(cause),
    }
}

impl DeliverySteps {
    /// Stores an input of the Job. It names no step and no attempt, so that it is never read
    /// as an output of the Job.
    pub(super) async fn store_input(
        &self,
        claim: &Claim,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<ArtifactRef, ArtifactError> {
        let meta = NewArtifact {
            project_id: claim.project_id,
            run_id: claim.run_id,
            step_id: None,
            attempt_id: None,
            name: name.to_owned(),
            media_type: media_type.to_owned(),
            created_by: actor(claim),
        };
        let limits = PutLimits {
            max_bytes: bytes.len() as u64,
            expected_sha256: None,
        };
        let body = Box::pin(futures::stream::iter([Ok(Bytes::from(bytes))]));
        let view = artifacts::upload(
            self.ports.catalog.as_ref(),
            self.ports.store.as_ref(),
            self.clock.as_ref(),
            meta,
            body,
            limits,
        )
        .await?;
        Ok(ArtifactRef {
            artifact_id: view.id,
            name: view.name,
        })
    }

    /// A stored artifact under the name it was stored with.
    pub(super) async fn reference(
        &self,
        claim: &Claim,
        artifact: ArtifactId,
    ) -> Result<ArtifactRef, ArtifactError> {
        let (view, _) = self
            .ports
            .catalog
            .find(claim.project_id, artifact)
            .await?
            .ok_or(ArtifactError::NotFound)?;
        Ok(ArtifactRef {
            artifact_id: view.id,
            name: view.name,
        })
    }

    /// The verified content of an artifact of at most `max_bytes`.
    pub(super) async fn read_artifact(
        &self,
        claim: &Claim,
        artifact: ArtifactId,
        max_bytes: usize,
    ) -> Result<Vec<u8>, ReadError> {
        let (catalog, store) = (self.ports.catalog.as_ref(), self.ports.store.as_ref());
        artifacts::verify(catalog, store, claim.project_id, artifact)
            .await
            .map_err(read_error)?;
        let (view, mut object) = artifacts::open(catalog, store, claim.project_id, artifact)
            .await
            .map_err(read_error)?;
        let mut bytes = Vec::new();
        // The bytes that are used are checked, not only the object before it was opened.
        let mut digest = ContentDigest::default();
        while let Some(chunk) = object.stream.next().await {
            let chunk = chunk.map_err(ReadError::Stream)?;
            if bytes.len() + chunk.len() > max_bytes {
                return Err(ReadError::Untrusted);
            }
            digest.update(&chunk);
            bytes.extend_from_slice(&chunk);
        }
        if !digest.matches(&view.sha256) {
            return Err(ReadError::Untrusted);
        }
        Ok(bytes)
    }
}
