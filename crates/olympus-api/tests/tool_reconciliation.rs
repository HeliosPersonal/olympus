//! Acceptance tests of the reservation and recovery of scoped Git, pull request and CI writes
//! (AC-06, T6): the world of `scoped_tools`, a disposable PostgreSQL
//! (`OLYMPUS_TEST_DATABASE_URL`), the real `git` binary and the fake GitHub of
//! `olympus-testkit`. No network outside the loopback interface.

#[path = "tool_reconciliation/blocked.rs"]
mod blocked;
#[path = "tool_reconciliation/crash.rs"]
mod crash;
#[path = "tool_reconciliation/lost.rs"]
mod lost;
#[path = "tool_reconciliation/review.rs"]
mod review;
#[path = "tool_reconciliation/support.rs"]
mod support;
#[path = "tool_reconciliation/worker.rs"]
mod worker;
#[path = "scoped_tools/support.rs"]
#[allow(dead_code)]
mod world;
