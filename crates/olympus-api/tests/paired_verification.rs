//! Acceptance tests of the verification of an exact Developer and QA commit pair (AC-07, T7):
//! the world of `scoped_tools`, a disposable PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`), the real
//! `git` binary, the fake GitHub of `olympus-testkit` and a scripted check runner. No check
//! command runs anywhere.

#[path = "paired_verification/invalidation.rs"]
mod invalidation;
#[path = "paired_verification/publish.rs"]
mod publish;
#[path = "paired_verification/support.rs"]
mod support;
#[path = "paired_verification/verify.rs"]
mod verify;
