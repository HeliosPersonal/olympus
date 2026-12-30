//! Registering, listing and editing release targets.

use chrono::{DateTime, Utc};
use olympus_app::release::{EvidenceError, NewReleaseTarget, TargetUse};
use olympus_domain::{
    domain::actor::Actor,
    ids::ProjectId,
    release::{is_image_digest, is_target_id, is_target_value},
};
use serde_json::json;
use sqlx::{PgConnection, Row, postgres::PgRow};

use super::{PgReleaseEvidence, lock_target, storage};
use crate::{
    ids::new_id,
    storage::audit::{self, NewAudit},
};

/// What depends on the target `$2` of project `$1` at time `$3`, the most urgent use first.
const IN_USE: &str = "WITH approval AS (
        SELECT ra.run_id, ra.expires_at, o.state::text AS operation_state, r.status::text AS run_status,
            EXISTS(SELECT 1 FROM olympus.release_approval_event e WHERE e.approval_id = ra.approval_id AND e.kind = 'consumed') AS consumed,
            EXISTS(SELECT 1 FROM olympus.release_approval_event e WHERE e.approval_id = ra.approval_id AND e.kind = 'revoked') AS revoked
        FROM olympus.release_approval ra
        JOIN olympus.operation o ON o.project_id = ra.project_id AND o.operation_key = ra.operation_key
        JOIN olympus.run r ON r.id = ra.run_id
        WHERE ra.project_id = $1 AND ra.target = $2
    ), released AS (
        SELECT c.run_id FROM olympus.release_candidate c
        JOIN olympus.release_target t ON t.id = c.target_id
        WHERE c.project_id = $1 AND t.target_id = $2 AND c.state <> 'superseded'
        UNION
        SELECT rr.run_id FROM olympus.release_rollback rr
        JOIN olympus.release_target t ON t.id = rr.target_id
        WHERE rr.project_id = $1 AND t.target_id = $2
    )
    SELECT CASE
        WHEN EXISTS(SELECT 1 FROM approval WHERE consumed AND operation_state NOT IN ('confirmed', 'failed'))
            THEN 'deploy_in_flight'
        WHEN EXISTS(SELECT 1 FROM approval WHERE NOT consumed AND NOT revoked AND expires_at >= $3
            AND operation_state NOT IN ('confirmed', 'failed') AND run_status NOT IN ('cancelling', 'cancelled', 'failed'))
            THEN 'approval_open'
        WHEN EXISTS(SELECT 1 FROM released p JOIN olympus.run r ON r.id = p.run_id
            WHERE r.status::text NOT IN ('succeeded', 'failed', 'cancelled')
            AND NOT EXISTS(SELECT 1 FROM approval a WHERE a.run_id = p.run_id AND a.operation_state = 'confirmed'))
            THEN 'release_pending'
    END";

async fn in_use(
    conn: &mut PgConnection,
    project: ProjectId,
    target: &str,
    now: DateTime<Utc>,
) -> Result<Option<TargetUse>, EvidenceError> {
    let found: Option<String> = sqlx::query_scalar(IN_USE)
        .bind(project.as_uuid())
        .bind(target)
        .bind(now)
        .fetch_one(conn)
        .await
        .map_err(storage)?;
    Ok(found.map(|code| match code.as_str() {
        "deploy_in_flight" => TargetUse::DeployInFlight,
        "approval_open" => TargetUse::ApprovalOpen,
        _ => TargetUse::ReleasePending,
    }))
}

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
        insert(&mut tx, project, &target, now).await?;
        record(
            &mut tx,
            project,
            actor,
            "release.target.registered",
            &target,
            now,
        )
        .await?;
        tx.commit().await.map_err(storage)?;
        Ok((project, true))
    }

    pub(super) async fn targets(
        &self,
        project: ProjectId,
    ) -> Result<Vec<NewReleaseTarget>, EvidenceError> {
        let select = format!(
            "SELECT target_id, {COLUMNS}, base_digest FROM olympus.release_target WHERE project_id = $1 ORDER BY target_id"
        );
        let rows = sqlx::query(&select)
            .bind(project.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        rows.iter().map(from_row).collect()
    }

    pub(super) async fn save(
        &self,
        actor: &Actor,
        project: ProjectId,
        mut target: NewReleaseTarget,
    ) -> Result<(NewReleaseTarget, bool), EvidenceError> {
        if !matches!(actor, Actor::Owner(_)) {
            return Err(EvidenceError::Forbidden);
        }
        if !is_valid(&target) {
            return Err(EvidenceError::InvalidTarget);
        }
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(storage)?;
        lock_target(&mut tx, project, &target.target_id).await?;
        let select = format!(
            "SELECT target_id, {COLUMNS}, base_digest FROM olympus.release_target WHERE project_id = $1 AND target_id = $2 FOR UPDATE"
        );
        let stored = sqlx::query(&select)
            .bind(project.as_uuid())
            .bind(&target.target_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?
            .as_ref()
            .map(from_row)
            .transpose()?;
        let Some(stored) = stored else {
            insert(&mut tx, project, &target, now).await?;
            record(
                &mut tx,
                project,
                actor,
                "release.target.registered",
                &target,
                now,
            )
            .await?;
            tx.commit().await.map_err(storage)?;
            return Ok((target, true));
        };
        // The release flow moves the base digest; an edit must not.
        if target.base_digest.is_some() && target.base_digest != stored.base_digest {
            return Err(EvidenceError::BaseDigestFixed);
        }
        target.base_digest = stored.base_digest.clone();
        if values(&stored) != values(&target) {
            // The target lock keeps approvals and claims out until this edit is written.
            if let Some(used) = in_use(&mut tx, project, &target.target_id, now).await? {
                return Err(EvidenceError::TargetInUse(used));
            }
            let update = format!(
                "UPDATE olympus.release_target SET ({COLUMNS}, updated_at) = ($3,$4,$5,$6,$7,$8,$9,$10,$11) WHERE project_id = $1 AND target_id = $2"
            );
            let mut query = sqlx::query(&update)
                .bind(project.as_uuid())
                .bind(&target.target_id);
            for value in values(&target) {
                query = query.bind(value);
            }
            query.bind(now).execute(&mut *tx).await.map_err(storage)?;
            record(
                &mut tx,
                project,
                actor,
                "release.target.updated",
                &target,
                now,
            )
            .await?;
            tx.commit().await.map_err(storage)?;
        }
        Ok((target, false))
    }
}

fn from_row(row: &PgRow) -> Result<NewReleaseTarget, EvidenceError> {
    let text = |name: &str| row.try_get::<String, _>(name).map_err(storage);
    Ok(NewReleaseTarget {
        target_id: text("target_id")?,
        namespace: text("namespace")?,
        deployment: text("deployment")?,
        image_repo: text("image_repo")?,
        public_host: text("public_host")?,
        source_repository: text("source_repository")?,
        source_workflow: text("source_workflow")?,
        deploy_repository: text("deploy_repository")?,
        deploy_workflow: text("deploy_workflow")?,
        base_digest: row.try_get("base_digest").map_err(storage)?,
    })
}

async fn insert(
    conn: &mut PgConnection,
    project: ProjectId,
    target: &NewReleaseTarget,
    now: DateTime<Utc>,
) -> Result<(), EvidenceError> {
    let insert = format!(
        "INSERT INTO olympus.release_target (id, project_id, target_id, {COLUMNS}, base_digest, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$13)"
    );
    let mut query = sqlx::query(&insert)
        .bind(new_id())
        .bind(project.as_uuid())
        .bind(&target.target_id);
    for value in values(target) {
        query = query.bind(value);
    }
    query
        .bind(&target.base_digest)
        .bind(now)
        .execute(conn)
        .await
        .map_err(storage)?;
    Ok(())
}

async fn record(
    conn: &mut PgConnection,
    project: ProjectId,
    actor: &Actor,
    event_name: &'static str,
    target: &NewReleaseTarget,
    now: DateTime<Utc>,
) -> Result<(), EvidenceError> {
    audit::append(
        conn,
        &NewAudit {
            project_id: Some(project),
            actor: actor.clone(),
            event_name,
            payload: json!({"schema_version":1,"target_id":target.target_id}),
            occurred_at: now,
        },
    )
    .await
    .map_err(storage)?;
    Ok(())
}
