//! Acceptance tests of the delivery of a task by agents (AC-08, T8): the world of
//! `scoped_tools`, a disposable PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`), the real `git` binary,
//! a fake cluster that plays the agents inside this process and a scripted check runner. No Job,
//! model, provider or repository command runs anywhere.

// reason: test code may spawn and read the environment
#![allow(clippy::disallowed_methods)]

#[path = "delivery_rework/agent.rs"]
mod agent;
#[path = "delivery_rework/candidate.rs"]
mod candidate;
#[path = "delivery_rework/ci.rs"]
mod ci;
#[path = "delivery_rework/cluster.rs"]
mod cluster;
#[path = "delivery_rework/evidence.rs"]
mod evidence;
#[path = "delivery_rework/faults.rs"]
mod faults;
#[path = "delivery_rework/flow.rs"]
mod flow;
#[path = "delivery_rework/refusals.rs"]
mod refusals;
#[path = "delivery_rework/results.rs"]
mod results;
#[path = "delivery_rework/rework.rs"]
mod rework;
#[path = "delivery_rework/security.rs"]
mod security;
#[path = "delivery_rework/support.rs"]
mod support;
#[path = "delivery_rework/usage.rs"]
mod usage;
#[path = "delivery_rework/usage_support.rs"]
mod usage_support;
