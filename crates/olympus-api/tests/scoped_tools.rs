//! Acceptance tests of the named push, pull request and CI tools (AC-05, T5): a disposable
//! PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`), the real `git` binary and the fake GitHub of
//! `olympus-testkit`. No network outside the loopback interface.

#[path = "scoped_tools/authorize.rs"]
mod authorize;
#[path = "scoped_tools/identity.rs"]
mod identity;
#[path = "scoped_tools/perform.rs"]
mod perform;
#[path = "scoped_tools/races.rs"]
mod races;
#[path = "scoped_tools/records.rs"]
mod records;
#[path = "scoped_tools/support.rs"]
mod support;
