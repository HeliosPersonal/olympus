//! constant-learning-poc T10, AC-10: one synthetic task goes with no browser through the agent
//! delivery, an exact-image smoke, a blocked and then a valid approval, one deployment of the
//! pinned digest, the observation and a rollback proposal that needs a new approval.
//!
//! The real worker, delivery steps and PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`) with the doubles
//! of the agent delivery slice. There is no staging target and no live write.

// reason: test code may spawn tasks and read the wall clock
#![allow(clippy::disallowed_methods)]

#[allow(dead_code)]
#[path = "agent_slice/mod.rs"]
mod harness;

#[path = "poc_release_lifecycle/delivery.rs"]
mod delivery;
#[path = "poc_release_lifecycle/gate.rs"]
mod gate;
#[path = "poc_release_lifecycle/rollback.rs"]
mod rollback;
#[path = "poc_release_lifecycle/rollout.rs"]
mod rollout;
#[path = "poc_release_lifecycle/smoke.rs"]
mod smoke;
#[path = "poc_release_lifecycle/world.rs"]
mod world;

use std::sync::Arc;

use chrono::{SubsecRound, Utc};
use olympus_testkit::ManualClock;
use world::{Slice, count};

// The orchestrator, the fake GitHub and its CI completer run beside blocking `git` calls.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn browser_closed_lifecycle_deploys_once_and_proposes_rollback() {
    olympus_testkit::git::require_git();
    let slice = Slice::set_up().await;
    let run = slice.start_run().await;
    assert_eq!(
        count(&slice.db.admin, "session").await,
        0,
        "L1: no browser or portal session starts the run"
    );

    let merged = delivery::deliver_to_approval(&slice, run).await;

    // The orchestrator is stopped; the decisions happen on a clock of the test.
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(6)));
    let approved = gate::decide(&slice, &clock, run, &merged).await;
    let released = rollout::deploy_and_observe(&slice, &clock, run, &approved).await;
    rollback::propose(&slice, &clock, run, &approved, &released).await;

    assert_eq!(
        count(&slice.db.admin, "session").await,
        0,
        "L1: no browser or portal session took part"
    );
}

#[tokio::test]
async fn smoke_of_another_digest_never_qualifies() {
    smoke::refused().await;
}
