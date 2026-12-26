//! AC-12 (agent-delivery T12): the verified tree reaches `main` through the integration pull
//! request, the candidate build is dispatched once for that commit and the Developer and QA pair
//! is recorded. The world of `delivery_rework`: a disposable PostgreSQL
//! (`OLYMPUS_TEST_DATABASE_URL`), the real `git` binary and `FakeGithub`. Real GitHub is not
//! exercised. Every wait of a step is on the `ManualClock`.

// reason: test code may spawn and read the environment
#![allow(clippy::disallowed_methods)]

#[allow(dead_code)]
#[path = "delivery_rework/candidate.rs"]
mod candidate;
#[allow(dead_code)]
#[path = "delivery_rework/cluster.rs"]
mod cluster;
#[allow(dead_code)]
#[path = "delivery_rework/faults.rs"]
mod faults;
#[allow(dead_code)]
#[path = "delivery_rework/flow.rs"]
mod flow;
#[allow(dead_code, unused_imports)]
#[path = "delivery_rework/support.rs"]
mod support;

#[path = "candidate_merge/build.rs"]
mod build;
#[path = "candidate_merge/common.rs"]
mod common;
#[path = "candidate_merge/guard.rs"]
mod guard;
#[path = "candidate_merge/merge.rs"]
mod merge;
