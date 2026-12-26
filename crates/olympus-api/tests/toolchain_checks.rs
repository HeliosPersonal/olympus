//! Acceptance tests of project toolchain images and check Jobs (AC-13, agent-delivery T13): the
//! world of `paired_verification`, a disposable PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`), the
//! built `olympus-admin` and a fake cluster inside this process. No Job runs anywhere.

// reason: test code may spawn and read the environment
#![allow(clippy::disallowed_methods)]

#[path = "toolchain_checks/admin.rs"]
mod admin;
#[path = "toolchain_checks/cluster.rs"]
mod cluster;
#[path = "toolchain_checks/job.rs"]
mod job;
// The shared world; each binary uses a part of it.
#[allow(dead_code)]
#[path = "paired_verification/support.rs"]
mod support;
