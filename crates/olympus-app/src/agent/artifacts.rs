//! Stores the artifacts of one attempt through the artifact upload use case.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId},
    workflow::step_result::ArtifactRef,
};

use super::ports::{ArtifactSinkError, AttemptArtifacts};
use crate::artifacts::{
    ArtifactCatalog, ArtifactError, NewArtifact,
    store::{ArtifactStore, ByteStream, PutLimits},
    upload,
};

pub struct CatalogArtifacts {
    catalog: Arc<dyn ArtifactCatalog>,
    store: Arc<dyn ArtifactStore>,
    clock: SharedClock,
    project: ProjectId,
    run: RunId,
    step: StepId,
    attempt: AttemptId,
    actor: Actor,
}

impl CatalogArtifacts {
    // reason: the artifact scope is the arguments themselves
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        catalog: Arc<dyn ArtifactCatalog>,
        store: Arc<dyn ArtifactStore>,
        clock: SharedClock,
        project: ProjectId,
        run: RunId,
        step: StepId,
        attempt: AttemptId,
        actor: Actor,
    ) -> Self {
        Self {
            catalog,
            store,
            clock,
            project,
            run,
            step,
            attempt,
            actor,
        }
    }
}

fn sink_error(error: ArtifactError) -> ArtifactSinkError {
    match error {
        ArtifactError::InvalidName
        | ArtifactError::InvalidMediaType
        | ArtifactError::TooLarge
        | ArtifactError::ChecksumMismatch => ArtifactSinkError::Invalid(error.to_string()),
        other => ArtifactSinkError::Adapter(Box::new(other)),
    }
}

#[async_trait]
impl AttemptArtifacts for CatalogArtifacts {
    async fn put(
        &self,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<ArtifactRef, ArtifactSinkError> {
        let meta = NewArtifact {
            project_id: self.project,
            run_id: self.run,
            step_id: Some(self.step),
            attempt_id: Some(self.attempt),
            name: name.to_owned(),
            media_type: media_type.to_owned(),
            created_by: self.actor.clone(),
        };
        let limits = PutLimits {
            max_bytes: bytes.len() as u64,
            expected_sha256: None,
        };
        let body: ByteStream = Box::pin(futures::stream::iter([Ok(Bytes::from(bytes))]));
        let view = upload(
            self.catalog.as_ref(),
            self.store.as_ref(),
            self.clock.as_ref(),
            meta,
            body,
            limits,
        )
        .await
        .map_err(sink_error)?;
        Ok(ArtifactRef {
            artifact_id: view.id,
            name: view.name,
        })
    }
}
