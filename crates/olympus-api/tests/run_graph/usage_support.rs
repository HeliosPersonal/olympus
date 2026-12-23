//! What the usage and cost cases set up: a small pool, prices, a pinned profile and Jobs.

// reason: test code reads the fixture through std
#![allow(clippy::disallowed_methods)]

use std::{path::PathBuf, sync::Arc, time::Duration};

use chrono::{SubsecRound, TimeDelta, Utc};
use olympus_app::{
    agent_jobs::ports::{
        JobAdmin, JobLedger, JobRequest, JobState, NewGrant, Reservation, job_ids,
    },
    execution::Claim,
    profiles::RoleProfiles,
    usage::{AttemptUsage, NewProviderAccount, ProviderAdmin, UsageLedger},
};
use olympus_domain::{
    agent_contract::{ClientKind, Effort, TaskEnvelope, ToolName, Usage},
    agent_jobs::AttemptOutcome,
    domain::actor::Actor,
    profiles::{FailoverPolicy, NewProfile, ProfileBudget},
    usage::parse_price_list,
    workflow::roles::Role,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    agent_jobs::{PgJobAdmin, PgJobLedger},
    profiles::PgRoleProfiles,
    usage::{PgProviderAccounts, PgUsageLedger},
};
use olympus_testkit::ManualClock;
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::support::World;

pub const MODEL: &str = "claude-sonnet-5";

/// `work`, or a failure that says what did not end.
pub async fn within<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(120), work)
        .await
        .unwrap_or_else(|_| panic!("{what} did not end"))
}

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

pub fn ledger(w: &World) -> PgUsageLedger {
    PgUsageLedger::new(w.db.app.clone(), Arc::new(SystemClock))
}

/// The first attempt of a new run.
pub async fn attempt(w: &World, key: &str) -> Claim {
    w.running(&format!("Usage {key}"), key).await;
    w.claim("context").await
}

/// Publishes the next price revision: the prices of `MODEL`, times `factor`.
pub async fn publish_prices_times(w: &World, factor: u64) {
    let prices = parse_price_list(&json!({MODEL: {
        "input": 3_000_000 * factor, "output": 15_000_000 * factor,
        "cache_read": 300_000 * factor, "cache_write": 3_750_000 * factor
    }}))
    .expect("a price list");
    PgProviderAccounts::new(w.db.app.clone(), Arc::new(SystemClock))
        .publish_pricing(&owner(), "main", prices)
        .await
        .expect("publish the prices");
}

pub async fn publish_prices(w: &World) {
    publish_prices_times(w, 1).await;
}

/// Complete usage of `MODEL` without any cache use.
pub fn reported(input: u64, output: u64) -> AttemptUsage {
    AttemptUsage {
        model: MODEL.into(),
        usage: Usage::Reported {
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: Some(0),
            cache_write_tokens: Some(0),
        },
        turn_count: 1,
        complete: true,
    }
}

pub async fn record(w: &World, claim: &Claim, usage: &AttemptUsage) -> bool {
    ledger(w)
        .record(&job_ids(claim), usage)
        .await
        .expect("record the usage")
}

/// Registers the account `main` and allows Jobs of these roles. Returns the grant.
pub async fn open_jobs(w: &World, monthly_fee_usd_micros: Option<u64>) -> Uuid {
    let clock = Arc::new(SystemClock);
    let account = NewProviderAccount {
        name: "main".into(),
        secret_ref: "olympus-provider-main".into(),
        monthly_fee_usd_micros,
    };
    PgProviderAccounts::new(w.db.app.clone(), clock.clone())
        .register(&owner(), "main", account)
        .await
        .expect("register the account");
    let admin = PgJobAdmin::new(w.db.app.clone(), clock);
    let roles = vec![Role::Developer, Role::Qa, Role::Oracle];
    for role in &roles {
        admin
            .publish_allowlist(&owner(), w.main, *role, vec!["api.anthropic.com".into()])
            .await
            .expect("publish an allowlist");
    }
    admin
        .issue_grant(
            &owner(),
            NewGrant {
                project_id: w.main,
                namespace: "olympus-agents".into(),
                roles,
                expires_at: Utc::now() + TimeDelta::days(1),
            },
        )
        .await
        .expect("issue a grant")
}

/// A Job of `role` for the attempt on the account, reserved and marked `state`, with the
/// ledger and the clock that time it.
pub async fn start_job(
    w: &World,
    grant: Uuid,
    claim: &Claim,
    role: Role,
    state: JobState,
) -> (PgJobLedger, Arc<ManualClock>) {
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
    envelope.role = role;
    // Reading is a tool of every role.
    envelope.permitted_tools = vec![ToolName::Read];
    envelope.deadline = Utc::now() + TimeDelta::hours(2);
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(0)));
    let jobs = PgJobLedger::new(w.db.app.clone(), clock.clone());
    let request = JobRequest {
        claim,
        grant_id: grant,
        envelope: &envelope,
    };
    let reserved = jobs
        .reserve(&actor(), &request, "olympus-agents")
        .await
        .expect("reserve");
    assert!(matches!(reserved, Reservation::Held(_)), "{reserved:?}");
    jobs.set_state(claim.attempt_id, state)
        .await
        .expect("mark the Job");
    (jobs, clock)
}

/// A succeeded Job of `role` that ran for 2 592 seconds, a thousandth of 30 days.
pub async fn charged_job(w: &World, grant: Uuid, claim: &Claim, role: Role) {
    let (jobs, clock) = start_job(w, grant, claim, role, JobState::Submitted).await;
    clock.advance(TimeDelta::seconds(2_592));
    jobs.finish(&actor(), claim.attempt_id, &AttemptOutcome::Succeeded)
        .await
        .expect("finish the Job");
}

pub fn actor() -> Actor {
    Actor::Orchestrator("t9-usage".into())
}
