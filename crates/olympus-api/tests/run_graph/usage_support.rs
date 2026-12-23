//! What the usage cases set up: a small pool, a pinned profile and a developer Job.

// reason: test code reads the fixture through std
#![allow(clippy::disallowed_methods)]

use std::{path::PathBuf, sync::Arc, time::Duration};

use chrono::{TimeDelta, Utc};
use olympus_app::{
    agent_jobs::ports::{JobAdmin, JobLedger, JobRequest, JobState, NewGrant, Reservation},
    execution::Claim,
    profiles::RoleProfiles,
    usage::{NewProviderAccount, ProviderAdmin},
};
use olympus_domain::{
    agent_contract::{ClientKind, Effort, TaskEnvelope, ToolName},
    domain::actor::Actor,
    profiles::{FailoverPolicy, NewProfile, ProfileBudget},
    workflow::roles::Role,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    agent_jobs::{PgJobAdmin, PgJobLedger},
    profiles::PgRoleProfiles,
    usage::PgProviderAccounts,
};
use sqlx::postgres::PgPoolOptions;

use crate::support::World;

pub const MODEL: &str = "claude-sonnet-5";

pub fn owner() -> Actor {
    Actor::Machine("olympus-admin".into())
}

pub fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/agent-clients")
        .join(name)
}

/// The world with an application pool that leaves connections to the other tests.
pub async fn world() -> World {
    let mut world = World::new().await;
    world.db.migrator.close().await;
    world.db.app.close().await;
    world.db.app = PgPoolOptions::new()
        .max_connections(4)
        .idle_timeout(Duration::from_millis(200))
        .acquire_timeout(Duration::from_secs(120))
        .connect(&world.db.url_for("olympus_app", &world.db.name))
        .await
        .expect("connect the application pool");
    world
}

/// A developer profile with this token limit of one attempt, pinned to the attempt.
pub async fn pin(w: &World, claim: &Claim, max_tokens: Option<u64>) {
    let profile = PgRoleProfiles::new(w.db.app.clone(), Arc::new(SystemClock))
        .publish(
            &owner(),
            NewProfile {
                project_id: w.main,
                role: Role::Developer,
                profile_key: "developer_usage".into(),
                client: ClientKind::ClaudeCode,
                model: MODEL.into(),
                effort: Some(Effort::Medium),
                instructions: "Work carefully.".into(),
                tools: vec![ToolName::Read],
                budget: ProfileBudget {
                    max_turns: 30,
                    max_tokens,
                    max_wall_ms: 600_000,
                    max_run_tokens: None,
                },
                failover: FailoverPolicy::default(),
            },
        )
        .await
        .unwrap_or_else(|_| panic!("publish the profile"));
    sqlx::query(
        "INSERT INTO olympus.attempt_pin (attempt_id,project_id,run_id,profile_id,\
         profile_revision,instructions_sha256,envelope_sha256,pinned_at) \
         VALUES ($1,$2,$3,$4,$5,decode(repeat('00',32),'hex'),decode(repeat('00',32),'hex'),now())",
    )
    .bind(claim.attempt_id.as_uuid())
    .bind(claim.project_id.as_uuid())
    .bind(claim.run_id.as_uuid())
    .bind(profile.id)
    .bind(profile.revision)
    .execute(&w.db.admin)
    .await
    .expect("pin the profile");
}

/// A submitted developer Job of the attempt on a subscription account.
pub async fn submit_job(w: &World, claim: &Claim) {
    let clock = Arc::new(SystemClock);
    let account = NewProviderAccount {
        name: "main".into(),
        secret_ref: "olympus-provider-main".into(),
        monthly_fee_usd_micros: None,
    };
    PgProviderAccounts::new(w.db.app.clone(), clock.clone())
        .register(&owner(), "main", account)
        .await
        .expect("register the account");
    let admin = PgJobAdmin::new(w.db.app.clone(), clock.clone());
    let grant = admin
        .issue_grant(
            &owner(),
            NewGrant {
                project_id: w.main,
                namespace: "olympus-agents".into(),
                roles: vec![Role::Developer],
                expires_at: Utc::now() + TimeDelta::days(1),
            },
        )
        .await
        .expect("issue a grant");
    admin
        .publish_allowlist(
            &owner(),
            w.main,
            Role::Developer,
            vec!["api.anthropic.com".into()],
        )
        .await
        .expect("publish an allowlist");

    let mut envelope: TaskEnvelope = serde_json::from_slice(
        &std::fs::read(fixture("envelopes/agent_developer.json")).expect("read the envelope"),
    )
    .expect("the fixture is an envelope");
    envelope.project_id = claim.project_id;
    envelope.run_id = claim.run_id;
    envelope.step_id = claim.step_id;
    envelope.attempt_id = claim.attempt_id;
    envelope.node_key = claim.node_key.clone();
    envelope.iteration = claim.iteration;
    envelope.deadline = Utc::now() + TimeDelta::hours(2);
    let jobs = PgJobLedger::new(w.db.app.clone(), clock);
    let request = JobRequest {
        claim,
        grant_id: grant,
        envelope: &envelope,
    };
    let reserved = jobs
        .reserve(
            &Actor::Orchestrator("t9-usage".into()),
            &request,
            "olympus-agents",
        )
        .await;
    let reserved = reserved.expect("reserve");
    assert!(matches!(reserved, Reservation::Held(_)), "{reserved:?}");
    jobs.set_state(claim.attempt_id, JobState::Submitted)
        .await
        .expect("mark the Job");
}
