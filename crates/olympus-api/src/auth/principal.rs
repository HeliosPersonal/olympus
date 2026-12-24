use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::actor::Actor,
    ids::{AttemptId, MemberId, ProjectId, RunId},
};
use uuid::Uuid;

pub use olympus_domain::domain::member::MemberRole;

#[derive(Debug, Clone)]
pub struct HumanPrincipal {
    pub member_id: MemberId,
    pub role: MemberRole,
    pub project_ids: Vec<ProjectId>,
    pub session_id: Uuid,
    pub auth_time: DateTime<Utc>,
}
#[derive(Debug, Clone)]
pub enum MachinePrincipal {
    GithubOidc {
        repository: String,
        git_ref: String,
        workflow: String,
        environment: Option<String>,
        project_id: ProjectId,
    },
    Webhook,
    /// The gateway of the owner channel; only the routes that name it accept it.
    OwnerChannel,
    AgentAttempt {
        attempt_id: AttemptId,
        run_id: RunId,
        project_id: ProjectId,
        fencing_token: i64,
    },
}
#[derive(Debug, Clone)]
pub enum Principal {
    Human(HumanPrincipal),
    Machine(MachinePrincipal),
}
impl Principal {
    pub fn actor(&self) -> Actor {
        match self {
            Self::Human(h) => match h.role {
                MemberRole::Owner => Actor::Owner(h.member_id),
                MemberRole::Observer => Actor::Observer(h.member_id),
            },
            Self::Machine(MachinePrincipal::GithubOidc { repository, .. }) => {
                Actor::Machine(format!("github-oidc:{repository}"))
            }
            Self::Machine(MachinePrincipal::Webhook) => Actor::Machine("github-webhook".into()),
            Self::Machine(MachinePrincipal::OwnerChannel) => Actor::Machine("owner-channel".into()),
            Self::Machine(MachinePrincipal::AgentAttempt { attempt_id, .. }) => {
                Actor::Machine(format!("agent:{attempt_id}"))
            }
        }
    }
    pub fn can_read_project(&self, p: ProjectId) -> bool {
        match self {
            Self::Human(h) => h.role == MemberRole::Owner || h.project_ids.contains(&p),
            Self::Machine(
                MachinePrincipal::GithubOidc { project_id, .. }
                | MachinePrincipal::AgentAttempt { project_id, .. },
            ) => *project_id == p,
            Self::Machine(MachinePrincipal::Webhook | MachinePrincipal::OwnerChannel) => false,
        }
    }
    pub fn can_write_project(&self, p: ProjectId) -> bool {
        match self {
            Self::Human(h) => h.role == MemberRole::Owner,
            Self::Machine(
                MachinePrincipal::GithubOidc { project_id, .. }
                | MachinePrincipal::AgentAttempt { project_id, .. },
            ) => *project_id == p,
            Self::Machine(MachinePrincipal::Webhook | MachinePrincipal::OwnerChannel) => false,
        }
    }
}
