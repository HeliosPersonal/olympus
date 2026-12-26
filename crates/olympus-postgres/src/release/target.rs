//! Registering a release target.

use olympus_app::release::{EvidenceError, NewReleaseTarget};
use olympus_domain::{
    domain::actor::Actor,
    ids::ProjectId,
    release::{is_image_digest, is_target_id, is_target_value},
};
use serde_json::json;

use super::{PgReleaseEvidence, lock_target, storage};
use crate::{
    ids::new_id,
    storage::audit::{self, NewAudit},
};

/// The stored columns of a target, in the order of [`values`].
const COLUMNS: &str = "namespace, deployment, image_repo, public_host, source_repository, source_workflow, deploy_repository, deploy_workflow";

fn values(target: &NewReleaseTarget) -> [&String; 8] {
    [
        &target.namespace,
        &target.deployment,
        &target.image_repo,
        &target.public_host,
        &target.source_repository,
        &target.source_workflow,
        &target.deploy_repository,
        &target.deploy_workflow,
    ]
}

fn is_valid(target: &NewReleaseTarget) -> bool {
    is_target_id(&target.target_id)
        && target.base_digest.as_deref().is_none_or(is_image_digest)
        && values(target).iter().all(|value| is_target_value(value))
}

impl PgReleaseEvidence {
    pub(super) async fn register(
        &self,
        actor: &Actor,
        slug: &str,
        target: NewReleaseTarget,
    ) -> Result<(ProjectId, bool), EvidenceError> {
        let admin = matches!(actor, Actor::Machine(name) if name == "olympus-admin");
        if !admin && !matches!(actor, Actor::Owner(_)) {
            return Err(EvidenceError::Forbidden);
        }
        if !is_valid(&target) {
            return Err(EvidenceError::InvalidTarget);
        }
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let project = sqlx::query_scalar("SELECT id FROM olympus.project WHERE slug = $1")
            .bind(slug)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?
            .map(ProjectId::from_uuid)
            .ok_or(EvidenceError::UnknownProject)?;
        lock_target(&mut tx, project, &target.target_id).await?;
        let stored: Option<(Vec<String>, Option<String>)> = sqlx::query_as(&format!("SELECT ARRAY[{COLUMNS}], base_digest FROM olympus.release_target WHERE project_id = $1 AND target_id = $2"))
            .bind(project.as_uuid())
            .bind(&target.target_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?;
        if let Some((stored, base_digest)) = stored {
            return if stored.iter().eq(values(&target)) && base_digest == target.base_digest {
                Ok((project, false))
            } else {
                Err(EvidenceError::Conflict)
            };
        }
        let insert = format!(
            "INSERT INTO olympus.release_target (id, project_id, target_id, {COLUMNS}, base_digest, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$13)"
        );
        let mut query = sqlx::query(&insert)
            .bind(new_id())
            .bind(project.as_uuid())
            .bind(&target.target_id);
        for value in values(&target) {
            query = query.bind(value);
        }
        query
            .bind(&target.base_digest)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        audit::append(
            &mut tx,
            &NewAudit {
                project_id: Some(project),
                actor: actor.clone(),
                event_name: "release.target.registered",
                payload: json!({"schema_version":1,"target_id":target.target_id}),
                occurred_at: now,
            },
        )
        .await
        .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok((project, true))
    }
}
