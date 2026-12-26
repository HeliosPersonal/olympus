//! Operator setup for role profiles and scoped agent Job grants.

use std::{io::Read, path::PathBuf, sync::Arc};

use chrono::{DateTime, Utc};
use olympus_app::{
    agent_jobs::ports::{JobAdmin, JobAdminError, NewGrant},
    profiles::{ProfileError, RoleProfiles},
};
use olympus_domain::{
    agent_contract::{ClientKind, Effort, ToolName},
    domain::actor::Actor,
    ids::ProjectId,
    profiles::{FailoverPolicy, NewProfile, ProfileBudget},
    workflow::roles::Role,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{PgPool, agent_jobs::PgJobAdmin, profiles::PgRoleProfiles};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("invalid setup input")]
    Invalid,
    #[error("cannot read setup file: {0}")]
    File(#[from] std::io::Error),
    #[error("invalid setup JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Profile(#[from] ProfileError),
    #[error(transparent)]
    Job(#[from] JobAdminError),
}

pub enum SetupCommand {
    Profile(ProjectId, PathBuf),
    Allowlist(ProjectId, Role, PathBuf),
    Grant(NewGrant),
}

pub fn parse(name: &str, flags: &[String]) -> Option<SetupCommand> {
    let mut pairs = std::collections::BTreeMap::new();
    for pair in flags.chunks_exact(2) {
        if pairs.insert(pair[0].as_str(), pair[1].as_str()).is_some() {
            return None;
        }
    }
    if flags.len() % 2 != 0 {
        return None;
    }
    let project = pairs.get("--project-id")?.parse().ok()?;
    match name {
        "publish-role-profile" if pairs.len() == 2 => {
            Some(SetupCommand::Profile(project, pairs.get("--file")?.into()))
        }
        "publish-egress-allowlist" if pairs.len() == 3 => Some(SetupCommand::Allowlist(
            project,
            pairs.get("--role")?.parse().ok()?,
            pairs.get("--hosts-file")?.into(),
        )),
        "issue-execution-grant" if pairs.len() == 4 => Some(SetupCommand::Grant(NewGrant {
            project_id: project,
            namespace: pairs.get("--namespace")?.to_string(),
            roles: pairs
                .get("--roles")?
                .split(',')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?,
            expires_at: DateTime::parse_from_rfc3339(pairs.get("--expires-at")?)
                .ok()?
                .with_timezone(&Utc),
        })),
        _ => None,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileFile {
    project_id: ProjectId,
    role: Role,
    profile_key: String,
    client: ClientKind,
    model: String,
    effort: Option<Effort>,
    instructions: String,
    tools: Vec<ToolName>,
    budget: ProfileBudget,
    failover: FailoverPolicy,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Result<T, SetupError> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(1_048_577)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 1_048_576 {
        return Err(SetupError::Invalid);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

pub async fn run(pool: PgPool, command: SetupCommand) -> Result<Value, SetupError> {
    let actor = Actor::Machine("olympus-admin".into());
    let clock = Arc::new(SystemClock);
    Ok(match command {
        SetupCommand::Profile(project, file) => {
            let profile: ProfileFile = read_json(&file)?;
            if profile.project_id != project {
                return Err(SetupError::Invalid);
            }
            let new = NewProfile {
                project_id: project,
                role: profile.role,
                profile_key: profile.profile_key,
                client: profile.client,
                model: profile.model,
                effort: profile.effort,
                instructions: profile.instructions,
                tools: profile.tools,
                budget: profile.budget,
                failover: profile.failover,
            };
            let published = PgRoleProfiles::new(pool, clock)
                .publish(&actor, new)
                .await?;
            json!({"event":"role_profile_published","project_id":project,"revision":published.revision})
        }
        SetupCommand::Allowlist(project, role, file) => {
            let hosts = read_json(&file)?;
            let revision = PgJobAdmin::new(pool, clock)
                .publish_allowlist(&actor, project, role, hosts)
                .await?;
            json!({"event":"egress_allowlist_published","project_id":project,"role":role,"revision":revision})
        }
        SetupCommand::Grant(grant) => {
            let project = grant.project_id;
            let id = PgJobAdmin::new(pool, clock)
                .issue_grant(&actor, grant)
                .await?;
            json!({"event":"execution_grant_issued","project_id":project,"grant_id":id})
        }
    })
}
