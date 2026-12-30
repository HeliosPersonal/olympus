//! Composition of the API ports with PostgreSQL adapters.
use crate::app::AppState;
use olympus_app::agent_jobs::ports::JobInputs;
use olympus_app::artifacts::{ArtifactCatalog, AttemptDirectory, RunDirectory};
use olympus_app::cost::CostSource;
use olympus_app::execution::WorkQueue;
use olympus_app::identity::IdentityStore;
use olympus_app::inbox::DecisionInbox;
use olympus_app::members::MemberAdmin;
use olympus_app::owner_channel::{
    OwnerCommands, OwnerControl, OwnerOutbox, OwnerPreferences, TelegramBinding,
};
use olympus_app::profiles::ProfileEditor;
use olympus_app::projects::ProjectRegistry;
use olympus_app::reads::PortalReads;
use olympus_app::release::ReleaseEvidence;
use olympus_app::release::approval::ReleaseApproval;
use olympus_app::release::observe::ReleaseObservations;
use olympus_app::runs::RunCommands;
use olympus_app::tasks::{TaskBoard, TaskIntakeStore};
use olympus_app::webhooks::WebhookLedger;
use olympus_app::workflow::revisions::WorkflowRevisions;
use olympus_domain::clock::SharedClock;
use olympus_domain::redact::Redactor;
use olympus_postgres::PgPool;
use olympus_postgres::agent_jobs::PgJobLedger;
use olympus_postgres::inbox::PgInbox;
use olympus_postgres::outbox::PgOutbox;
use olympus_postgres::owner_channel::{
    PgActionTokens, PgOwnerPreferences, PgOwnerStore, PgRunControl, PgRunUsage, PgTelegramBinding,
};
use olympus_postgres::profiles::PgRoleProfiles;
use olympus_postgres::release::observe::PgReleaseObservations;
use olympus_postgres::release::{PgReleaseApproval, PgReleaseEvidence};
use olympus_postgres::usage::PgCostSource;
use olympus_postgres::workflow::revisions::PgWorkflowRevisions;
use olympus_postgres::{
    PgArtifactCatalog, PgAttemptDirectory, PgCapacity, PgExecution, PgIdentity, PgMemberAdmin,
    PgPortalReads, PgProjectRegistry, PgRunCommands, PgRunDirectory, PgTaskBoard,
    PgTaskIntakeStore, PgWebhookLedger,
};
use std::sync::Arc;

impl AppState {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        let redactor = Redactor::default();
        let owner_control = owner_control(&pool, clock.clone());
        let preferences = preferences(&pool, clock.clone());
        let commands = Arc::new(OwnerCommands {
            control: owner_control.clone(),
            store: owner_control.store.clone(),
            tokens: Arc::new(PgActionTokens::new(pool.clone(), clock.clone())),
            preferences: preferences.clone(),
            usage: Arc::new(PgRunUsage::new(pool.clone())),
            clock: clock.clone(),
            redactor: redactor.clone(),
        });
        Self {
            source_revision: None,
            portal_root: Arc::from(std::path::Path::new("/opt/olympus/portal")),
            owner_control,
            preferences,
            release: release(&pool, clock.clone()),
            approval: approval(&pool, clock.clone()),
            observations: observations(&pool, clock.clone()),
            integrations: crate::routes::integrations::Integrations::from_lookup(&|_| None),
            identity: identity(&pool),
            members: members(&pool),
            reads: reads(&pool),
            projects: projects(&pool, clock.clone()),
            runs: runs(&pool, clock.clone()),
            tasks: tasks(&pool, clock.clone()),
            intake: intake(&pool, clock.clone()),
            webhooks: webhooks(&pool, clock.clone()),
            profiles: profiles(&pool, clock.clone()),
            workflows: workflows(&pool, clock.clone()),
            work_queue: work_queue(&pool, clock.clone()),
            artifact_catalog: artifact_catalog(&pool),
            attempt_directory: attempt_directory(&pool),
            run_directory: run_directory(&pool),
            job_inputs: job_inputs(&pool, clock.clone()),
            telegram_binding: telegram_binding(&pool, clock.clone()),
            commands,
            outbox: outbox(&pool, clock.clone()),
            redactor,
            clock,
            artifacts: Arc::new(crate::artifacts::UnconfiguredStore),
            artifact_max_bytes: 268_435_456,
            cost: cost(&pool),
            inbox: inbox(&pool),
        }
    }
}

pub fn owner_control(pool: &PgPool, clock: SharedClock) -> Arc<OwnerControl> {
    Arc::new(OwnerControl {
        capacity: Arc::new(PgCapacity::new(pool.clone(), clock.clone())),
        store: Arc::new(PgOwnerStore::new(pool.clone(), clock.clone())),
        runs: Arc::new(PgRunControl::new(pool.clone(), clock.clone())),
        tasks: tasks(pool, clock),
    })
}
pub fn preferences(pool: &PgPool, clock: SharedClock) -> Arc<dyn OwnerPreferences> {
    Arc::new(PgOwnerPreferences::new(pool.clone(), clock))
}
pub fn release(pool: &PgPool, clock: SharedClock) -> Arc<dyn ReleaseEvidence> {
    Arc::new(PgReleaseEvidence::new(pool.clone(), clock))
}
pub fn approval(pool: &PgPool, clock: SharedClock) -> Arc<dyn ReleaseApproval> {
    Arc::new(PgReleaseApproval::new(pool.clone(), clock))
}
pub fn observations(pool: &PgPool, clock: SharedClock) -> Arc<dyn ReleaseObservations> {
    Arc::new(PgReleaseObservations::new(pool.clone(), clock))
}
pub fn cost(pool: &PgPool) -> Arc<dyn CostSource> {
    Arc::new(PgCostSource::new(pool.clone()))
}
pub fn telegram_binding(pool: &PgPool, clock: SharedClock) -> Arc<dyn TelegramBinding> {
    Arc::new(PgTelegramBinding::new(pool.clone(), clock))
}
pub fn outbox(pool: &PgPool, clock: SharedClock) -> Arc<dyn OwnerOutbox> {
    Arc::new(PgOutbox::new(pool.clone(), clock))
}
pub fn inbox(pool: &PgPool) -> Arc<dyn DecisionInbox> {
    Arc::new(PgInbox::new(pool.clone()))
}
pub fn artifact_catalog(pool: &PgPool) -> Arc<dyn ArtifactCatalog> {
    Arc::new(PgArtifactCatalog::new(pool.clone()))
}
pub fn attempt_directory(pool: &PgPool) -> Arc<dyn AttemptDirectory> {
    Arc::new(PgAttemptDirectory::new(pool.clone()))
}
pub fn run_directory(pool: &PgPool) -> Arc<dyn RunDirectory> {
    Arc::new(PgRunDirectory::new(pool.clone()))
}
pub fn job_inputs(pool: &PgPool, clock: SharedClock) -> Arc<dyn JobInputs> {
    Arc::new(PgJobLedger::new(pool.clone(), clock))
}
pub fn identity(pool: &PgPool) -> Arc<dyn IdentityStore> {
    Arc::new(PgIdentity::new(pool.clone()))
}
pub fn reads(pool: &PgPool) -> Arc<dyn PortalReads> {
    Arc::new(PgPortalReads::new(pool.clone()))
}
pub fn projects(pool: &PgPool, clock: SharedClock) -> Arc<dyn ProjectRegistry> {
    Arc::new(PgProjectRegistry::new(pool.clone(), clock))
}
pub fn workflows(pool: &PgPool, clock: SharedClock) -> Arc<dyn WorkflowRevisions> {
    Arc::new(PgWorkflowRevisions::new(pool.clone(), clock))
}
pub fn profiles(pool: &PgPool, clock: SharedClock) -> Arc<dyn ProfileEditor> {
    Arc::new(PgRoleProfiles::new(pool.clone(), clock))
}
pub fn webhooks(pool: &PgPool, clock: SharedClock) -> Arc<dyn WebhookLedger> {
    Arc::new(PgWebhookLedger::new(pool.clone(), clock))
}
pub fn members(pool: &PgPool) -> Arc<dyn MemberAdmin> {
    Arc::new(PgMemberAdmin::new(pool.clone()))
}
pub fn runs(pool: &PgPool, clock: SharedClock) -> Arc<dyn RunCommands> {
    Arc::new(PgRunCommands::new(pool.clone(), clock))
}
pub fn tasks(pool: &PgPool, clock: SharedClock) -> Arc<dyn TaskBoard> {
    Arc::new(PgTaskBoard::new(pool.clone(), clock))
}
pub fn intake(pool: &PgPool, clock: SharedClock) -> Arc<dyn TaskIntakeStore> {
    Arc::new(PgTaskIntakeStore::new(pool.clone(), clock))
}
pub fn work_queue(pool: &PgPool, clock: SharedClock) -> Arc<dyn WorkQueue> {
    Arc::new(PgExecution::new(pool.clone(), clock))
}
