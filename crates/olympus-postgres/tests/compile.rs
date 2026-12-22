use olympus_app::artifacts::{ArtifactCatalog, AttemptDirectory, RunDirectory};
use olympus_postgres::{PgArtifactCatalog, PgAttemptDirectory, PgRunDirectory};

#[test]
fn adapters_implement_application_ports() {
    fn catalog<T: ArtifactCatalog>() {}
    fn attempt<T: AttemptDirectory>() {}
    fn run<T: RunDirectory>() {}
    catalog::<PgArtifactCatalog>();
    attempt::<PgAttemptDirectory>();
    run::<PgRunDirectory>();
}
