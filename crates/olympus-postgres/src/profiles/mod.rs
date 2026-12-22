//! PostgreSQL store of role profile revisions.

use async_trait::async_trait;
use olympus_app::profiles::{ProfileError, RoleProfiles};
use olympus_domain::{
    agent_contract::{ClientKind, Effort, ToolName},
    clock::SharedClock,
    domain::actor::Actor,
    ids::ProjectId,
    profiles::{NewProfile, ProfileRevision, validate_profile},
    workflow::roles::Role,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::{PgPool, Row, postgres::PgRow};

use crate::{
    ids::new_id,
    storage::audit::{self, NewAudit},
};

pub struct PgRoleProfiles {
    pool: PgPool,
    clock: SharedClock,
}

impl PgRoleProfiles {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn adapter(error: impl std::error::Error + Send + Sync + 'static) -> ProfileError {
    ProfileError::Adapter(Box::new(error))
}

/// A stored snake_case name back to its unit enum.
fn named<T: DeserializeOwned>(name: String) -> Result<T, ProfileError> {
    serde_json::from_value(Value::String(name)).map_err(adapter)
}

fn to_json(value: &impl Serialize) -> Result<Value, ProfileError> {
    serde_json::to_value(value).map_err(adapter)
}

fn decode(row: &PgRow) -> Result<ProfileRevision, ProfileError> {
    let text = |column: &str| row.try_get::<String, _>(column).map_err(adapter);
    let effort: Option<String> = row.try_get("effort").map_err(adapter)?;
    let tools: Vec<String> = row.try_get("tools").map_err(adapter)?;
    let budget: Value = row.try_get("budget").map_err(adapter)?;
    let failover: Value = row.try_get("failover").map_err(adapter)?;
    Ok(ProfileRevision {
        id: row.try_get("id").map_err(adapter)?,
        revision: row.try_get("revision").map_err(adapter)?,
        published_by: text("published_by")?,
        published_at: row.try_get("published_at").map_err(adapter)?,
        profile: NewProfile {
            project_id: ProjectId::from_uuid(row.try_get("project_id").map_err(adapter)?),
            role: named::<Role>(text("role")?)?,
            profile_key: text("profile_key")?,
            client: named::<ClientKind>(text("client")?)?,
            model: text("model")?,
            effort: effort.map(named::<Effort>).transpose()?,
            instructions: text("instructions")?,
            tools: tools
                .into_iter()
                .map(named::<ToolName>)
                .collect::<Result<_, _>>()?,
            budget: serde_json::from_value(budget).map_err(adapter)?,
            failover: serde_json::from_value(failover).map_err(adapter)?,
        },
    })
}

#[async_trait]
impl RoleProfiles for PgRoleProfiles {
    async fn publish(
        &self,
        actor: &Actor,
        new: NewProfile,
    ) -> Result<ProfileRevision, ProfileError> {
        validate_profile(&new).map_err(ProfileError::Invalid)?;
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        // Serializes the publishers of one key, so that revisions have no gap or clash.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("{}/{}", new.project_id, new.profile_key))
            .execute(&mut *tx)
            .await
            .map_err(adapter)?;
        let revision: i32 = sqlx::query_scalar("SELECT COALESCE(max(revision), 0) + 1 FROM olympus.role_profile_revision WHERE project_id=$1 AND profile_key=$2")
            .bind(new.project_id.as_uuid())
            .bind(&new.profile_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(adapter)?;
        let published = ProfileRevision {
            id: new_id(),
            revision,
            published_by: actor.as_history_string(),
            published_at: self.clock.now(),
            profile: new,
        };
        let profile = &published.profile;
        let tools: Vec<&str> = profile.tools.iter().map(ToolName::as_str).collect();
        sqlx::query("INSERT INTO olympus.role_profile_revision (id,project_id,role,profile_key,revision,client,model,effort,instructions,tools,budget,failover,published_by,published_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)")
            .bind(published.id)
            .bind(profile.project_id.as_uuid())
            .bind(profile.role.as_str())
            .bind(&profile.profile_key)
            .bind(revision)
            .bind(profile.client.as_str())
            .bind(&profile.model)
            .bind(profile.effort.map(|effort| effort.as_str()))
            .bind(&profile.instructions)
            .bind(tools)
            .bind(to_json(&profile.budget)?)
            .bind(to_json(&profile.failover)?)
            .bind(&published.published_by)
            .bind(published.published_at)
            .execute(&mut *tx)
            .await
            .map_err(adapter)?;
        let event = NewAudit {
            project_id: Some(profile.project_id),
            actor: actor.clone(),
            event_name: "agent.profile.published",
            payload: json!({
                "schema_version": 1,
                "profile_key": profile.profile_key,
                "revision": revision,
                "role": profile.role,
            }),
            occurred_at: published.published_at,
        };
        audit::append(&mut tx, &event).await.map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(published)
    }

    async fn latest(
        &self,
        project: ProjectId,
        profile_key: &str,
    ) -> Result<Option<ProfileRevision>, ProfileError> {
        let row = sqlx::query("SELECT * FROM olympus.role_profile_revision WHERE project_id=$1 AND profile_key=$2 ORDER BY revision DESC LIMIT 1")
            .bind(project.as_uuid())
            .bind(profile_key)
            .fetch_optional(&self.pool)
            .await
            .map_err(adapter)?;
        row.as_ref().map(decode).transpose()
    }
}
