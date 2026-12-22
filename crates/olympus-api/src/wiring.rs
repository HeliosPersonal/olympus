//! Composition of the API ports with PostgreSQL adapters.
use olympus_app::artifacts::{ArtifactCatalog, AttemptDirectory, RunDirectory};
use olympus_app::identity::IdentityStore;
use olympus_app::members::MemberAdmin;
use olympus_app::reads::PortalReads;
use olympus_app::webhooks::WebhookLedger;
use olympus_postgres::PgPool;
use olympus_postgres::{
    PgArtifactCatalog, PgAttemptDirectory, PgIdentity, PgMemberAdmin, PgPortalReads,
    PgRunDirectory, PgWebhookLedger,
};
use std::sync::Arc;

pub fn artifact_catalog(pool: &PgPool) -> Arc<dyn ArtifactCatalog> {
    Arc::new(PgArtifactCatalog::new(pool.clone()))
}
pub fn attempt_directory(pool: &PgPool) -> Arc<dyn AttemptDirectory> {
    Arc::new(PgAttemptDirectory::new(pool.clone()))
}
pub fn run_directory(pool: &PgPool) -> Arc<dyn RunDirectory> {
    Arc::new(PgRunDirectory::new(pool.clone()))
}
pub fn identity(pool: &PgPool) -> Arc<dyn IdentityStore> {
    Arc::new(PgIdentity::new(pool.clone()))
}
pub fn reads(pool: &PgPool) -> Arc<dyn PortalReads> {
    Arc::new(PgPortalReads::new(pool.clone()))
}
pub fn webhooks(pool: &PgPool) -> Arc<dyn WebhookLedger> {
    Arc::new(PgWebhookLedger::new(pool.clone()))
}
pub fn members(pool: &PgPool) -> Arc<dyn MemberAdmin> {
    Arc::new(PgMemberAdmin::new(pool.clone()))
}
