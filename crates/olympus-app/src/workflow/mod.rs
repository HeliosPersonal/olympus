//! Context packs, analyst briefs and the inputs that role attempts pin.

pub mod analyst_brief;
pub mod attempt_pin;
pub mod context_pack;
pub mod ledger;
pub mod repo;
pub mod revisions;

use bytes::Bytes;
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId},
};
use std::sync::Arc;

use crate::artifacts::{
    self, ArtifactCatalog, ArtifactError, ArtifactView, NewArtifact,
    store::{ArtifactStore, PutLimits},
};

/// Artifact metadata of a submitted document.
fn document_meta(
    actor: &Actor,
    (project_id, run_id): (ProjectId, RunId),
    attempt_id: Option<AttemptId>,
    name: String,
) -> NewArtifact {
    NewArtifact {
        project_id,
        run_id,
        step_id: None,
        attempt_id,
        name,
        media_type: "application/json".to_owned(),
        created_by: actor.clone(),
    }
}

/// Where the submitted documents are stored.
struct Documents {
    catalog: Arc<dyn ArtifactCatalog>,
    store: Arc<dyn ArtifactStore>,
}

impl Documents {
    async fn upload(
        &self,
        clock: &dyn Clock,
        meta: NewArtifact,
        bytes: Vec<u8>,
    ) -> Result<ArtifactView, ArtifactError> {
        let limits = PutLimits {
            max_bytes: bytes.len() as u64,
            expected_sha256: None,
        };
        let body = Box::pin(futures::stream::iter([Ok(Bytes::from(bytes))]));
        artifacts::upload(
            self.catalog.as_ref(),
            self.store.as_ref(),
            clock,
            meta,
            body,
            limits,
        )
        .await
    }
}
