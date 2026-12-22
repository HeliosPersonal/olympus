//! Acceptance tests for isolated agent Jobs (AC-04, T4): the rendered Job, the grant and account
//! ledger, the Job runner and the reaper.
//!
//! They run against a fake cluster API on a local socket and a disposable PostgreSQL
//! (`OLYMPUS_TEST_DATABASE_URL`). There is no cluster, no provider call and no real credential.

// reason: test code may read the environment and spawn the fake server
#![allow(clippy::disallowed_methods)]

#[path = "job_boundaries/fake_cluster.rs"]
mod fake_cluster;
#[path = "job_boundaries/reap.rs"]
mod reap;
#[path = "job_boundaries/render.rs"]
mod render;
#[path = "job_boundaries/submit.rs"]
mod submit;
#[path = "job_boundaries/support.rs"]
mod support;
#[path = "job_boundaries/watch.rs"]
mod watch;
