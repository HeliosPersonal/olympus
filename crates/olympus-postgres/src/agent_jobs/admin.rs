//! Grants and egress allowlists, which the owner issues.

use async_trait::async_trait;
use olympus_app::agent_jobs::ports::{JobAdmin, JobAdminError, NewGrant};
use olympus_domain::{
    agent_jobs::{is_allowed_host_pattern, is_namespace},
    clock::SharedClock,
    domain::actor::Actor,
    ids::ProjectId,
    workflow::roles::Role,
};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    ids::new_id,
    storage::audit::{self, NewAudit},
};

const MAX_HOSTS: usize = 100;

pub struct PgJobAdmin {
    pool: PgPool,
    clock: SharedClock,
}

impl PgJobAdmin {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn adapter(error: impl std::error::Error + Send + Sync + 'static) -> JobAdminError {
    JobAdminError::Adapter(Box::new(error))
}

fn require(ok: bool, field: &'static str) -> Result<(), JobAdminError> {
    if ok {
        Ok(())
    } else {
        Err(JobAdminError::Invalid(field))
    }
}

fn has_repeats<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .any(|(index, item)| items[..index].contains(item))
}

#[async_trait]
impl JobAdmin for PgJobAdmin {
    async fn issue_grant(&self, actor: &Actor, new: NewGrant) -> Result<Uuid, JobAdminError> {
        let now = self.clock.now();
        require(is_namespace(&new.namespace), "namespace")?;
        require(!new.roles.is_empty() && !has_repeats(&new.roles), "roles")?;
        require(new.expires_at > now, "expires_at")?;
        let id = new_id();
        let roles: Vec<&str> = new.roles.iter().map(Role::as_str).collect();
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        sqlx::query(
            "INSERT INTO olympus.execution_grant \
             (id,project_id,namespace,roles,expires_at,created_by,created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(id)
        .bind(new.project_id.as_uuid())
        .bind(&new.namespace)
        .bind(&roles)
        .bind(new.expires_at)
        .bind(actor.as_history_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(adapter)?;
        let event = NewAudit {
            project_id: Some(new.project_id),
            actor: actor.clone(),
            event_name: "agent.grant.issued",
            payload: json!({
                "schema_version": 1,
                "grant_id": id,
                "namespace": new.namespace,
                "roles": roles,
                "expires_at": new.expires_at,
            }),
            occurred_at: now,
        };
        audit::append(&mut tx, &event).await.map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(id)
    }

    async fn revoke_grant(
        &self,
        actor: &Actor,
        project: ProjectId,
        grant: Uuid,
    ) -> Result<bool, JobAdminError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        let revoked = sqlx::query(
            "UPDATE olympus.execution_grant SET revoked_at=$3 \
             WHERE id=$1 AND project_id=$2 AND revoked_at IS NULL AND expires_at>$3",
        )
        .bind(grant)
        .bind(project.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(adapter)?
        .rows_affected();
        if revoked == 0 {
            return Ok(false);
        }
        let event = NewAudit {
            project_id: Some(project),
            actor: actor.clone(),
            event_name: "agent.grant.revoked",
            payload: json!({"schema_version": 1, "grant_id": grant}),
            occurred_at: now,
        };
        audit::append(&mut tx, &event).await.map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(true)
    }

    async fn publish_allowlist(
        &self,
        actor: &Actor,
        project: ProjectId,
        role: Role,
        hosts: Vec<String>,
    ) -> Result<i32, JobAdminError> {
        require(
            (1..=MAX_HOSTS).contains(&hosts.len())
                && hosts.iter().all(|host| is_allowed_host_pattern(host))
                && !has_repeats(&hosts),
            "hosts",
        )?;
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        // Serializes the publishers of one role, so that revisions have no gap or clash.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("egress_allowlist:{project}:{}", role.as_str()))
            .execute(&mut *tx)
            .await
            .map_err(adapter)?;
        let now = self.clock.now();
        let revision: i32 = sqlx::query_scalar(
            "INSERT INTO olympus.egress_allowlist_revision \
             (id,project_id,role,revision,hosts,published_by,published_at) \
             SELECT $1,$2,$3,COALESCE(max(revision),0)+1,$4,$5,$6 \
             FROM olympus.egress_allowlist_revision WHERE project_id=$2 AND role=$3 \
             RETURNING revision",
        )
        .bind(new_id())
        .bind(project.as_uuid())
        .bind(role.as_str())
        .bind(&hosts)
        .bind(actor.as_history_string())
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(adapter)?;
        let event = NewAudit {
            project_id: Some(project),
            actor: actor.clone(),
            event_name: "agent.egress_allowlist.published",
            payload: json!({
                "schema_version": 1,
                "role": role,
                "revision": revision,
                "hosts": hosts,
            }),
            occurred_at: now,
        };
        audit::append(&mut tx, &event).await.map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(revision)
    }
}
