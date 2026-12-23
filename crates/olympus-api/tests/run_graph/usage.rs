//! AC-09 the usage ledger on runs of the default graph (agent-delivery T9): the recorded
//! fixtures of the CLI, repeated writes, attempts without a Job and untrusted counts. There is
//! no cluster, no provider call and no real credential.

// reason: test code reads the fixture through std
#![allow(clippy::disallowed_methods)]

use std::{path::PathBuf, sync::Arc};

use chrono::Utc;
use futures::future::join_all;
use olympus_app::{
    agent_jobs::ports::job_ids,
    delivery::ports::{RunSources, TranscriptFacts},
    execution::Claim,
    usage::{AttemptUsage, ProviderAdmin, TokenGate, UsageLedger},
};
use olympus_domain::{
    agent_contract::Usage,
    domain::actor::Actor,
    usage::{is_complete, parse_price_list},
    workflow::step_result::StepResult,
};
use olympus_integrations::delivery_sources::GitRunSources;
use olympus_platform::clock::SystemClock;
use olympus_postgres::usage::{PgProviderAccounts, PgUsageLedger};
use serde_json::json;
use uuid::Uuid;

use crate::{
    support::World,
    usage_support::{MODEL, fixture, owner, pin, submit_job, world},
};

fn actor() -> Actor {
    Actor::Orchestrator("t9-usage".into())
}

fn ledger(w: &World) -> PgUsageLedger {
    PgUsageLedger::new(w.db.app.clone(), Arc::new(SystemClock))
}

/// The first attempt of a new run.
async fn attempt(w: &World, key: &str) -> Claim {
    w.running(&format!("Usage {key}"), key).await;
    w.claim("context").await
}

async fn publish_prices(w: &World) {
    let prices = parse_price_list(&json!({MODEL: {
        "input": 3_000_000, "output": 15_000_000,
        "cache_read": 300_000, "cache_write": 3_750_000
    }}))
    .expect("a price list");
    PgProviderAccounts::new(w.db.app.clone(), Arc::new(SystemClock))
        .publish_pricing(&owner(), "main", prices)
        .await
        .expect("publish the prices");
}

/// What the parser of the delivery reads from a recorded run of the CLI.
fn facts(name: &str) -> TranscriptFacts {
    let lines: Vec<String> = std::fs::read_to_string(fixture(&format!("claude/{name}.jsonl")))
        .expect("read the fixture")
        .lines()
        .map(str::to_owned)
        .collect();
    let sources = GitRunSources::new(PathBuf::from("unused"), PathBuf::from("unused"));
    sources.transcript(&lines, "claude-requested", Utc::now())
}

fn recorded(facts: &TranscriptFacts) -> AttemptUsage {
    AttemptUsage {
        model: facts.resolved_model.name.clone(),
        complete: is_complete(true, &facts.usage),
        turn_count: u32::try_from(facts.turns.len()).expect("few turns"),
        usage: facts.usage.clone(),
    }
}

fn reported(input: u64, output: u64) -> AttemptUsage {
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

async fn record(w: &World, claim: &Claim, usage: &AttemptUsage) -> bool {
    ledger(w)
        .record(&job_ids(claim), usage)
        .await
        .expect("record the usage")
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Row {
    role: Option<String>,
    billing_mode: String,
    model: String,
    turn_count: i32,
    complete: bool,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
    cache_write_tokens: Option<i64>,
    pricing_revision: Option<i32>,
    estimate_usd_micros: Option<i64>,
    exhaustion: Option<String>,
}

/// The one usage row of the attempt.
async fn row(w: &World, claim: &Claim) -> Row {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT role,billing_mode,model,turn_count,complete,input_tokens,output_tokens,\
         cache_read_tokens,cache_write_tokens,pricing_revision,estimate_usd_micros,exhaustion \
         FROM olympus.attempt_usage WHERE attempt_id=$1 AND run_id=$2 AND project_id=$3",
    )
    .bind(claim.attempt_id.as_uuid())
    .bind(claim.run_id.as_uuid())
    .bind(claim.project_id.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .expect("read the usage");
    let [row] = <[Row; 1]>::try_from(rows).unwrap_or_else(|rows| panic!("not one row: {rows:?}"));
    row
}

async fn count(w: &World, sql: &str, id: Uuid) -> i64 {
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&w.db.admin)
        .await
        .expect("count rows")
}

#[tokio::test]
async fn replayed_fixtures_record_usage() {
    let w = world().await;
    publish_prices(&w).await;
    let with_job = attempt(&w, "replay-success").await;
    submit_job(&w, &with_job).await;

    let success = facts("success");
    assert!(record(&w, &with_job, &recorded(&success)).await);
    assert_eq!(
        row(&w, &with_job).await,
        Row {
            role: Some("developer".into()),
            billing_mode: "subscription".into(),
            model: MODEL.into(),
            turn_count: 3,
            complete: true,
            input_tokens: Some(3_000),
            output_tokens: Some(500),
            cache_read_tokens: Some(1_200),
            cache_write_tokens: Some(300),
            pricing_revision: Some(1),
            estimate_usd_micros: Some(17_985),
            exhaustion: None,
        }
    );

    let without = attempt(&w, "replay-missing").await;
    let missing = facts("success_missing_usage");
    assert!(record(&w, &without, &recorded(&missing)).await);
    let stored = row(&w, &without).await;
    assert_eq!(
        (stored.model.as_str(), stored.turn_count, stored.complete),
        (MODEL, 3, false)
    );
    assert_eq!(
        (
            stored.input_tokens,
            stored.output_tokens,
            stored.cache_read_tokens,
            stored.cache_write_tokens,
            stored.pricing_revision,
            stored.estimate_usd_micros,
        ),
        (None, None, None, None, None, None),
        "unknown usage is not zero"
    );
}

#[tokio::test]
async fn duplicate_usage_does_not_add_cost() {
    let w = world().await;
    publish_prices(&w).await;

    let claim = attempt(&w, "duplicate-twice").await;
    assert!(record(&w, &claim, &reported(1_000, 100)).await);
    let first = row(&w, &claim).await;
    assert_eq!(first.estimate_usd_micros, Some(4_500));
    // A later report of the same attempt changes nothing, whatever it says.
    publish_prices(&w).await;
    assert!(!record(&w, &claim, &reported(9_000, 900)).await);
    assert_eq!(row(&w, &claim).await, first);

    let claim = attempt(&w, "duplicate-concurrent").await;
    let usage = reported(1_000, 100);
    let inserted = join_all((0..6).map(|_| record(&w, &claim, &usage))).await;
    assert_eq!(inserted.iter().filter(|new| **new).count(), 1);
    let stored = row(&w, &claim).await;
    assert_eq!(
        (stored.input_tokens, stored.output_tokens),
        (Some(1_000), Some(100))
    );
}

#[tokio::test]
async fn attempt_without_job_is_api_key() {
    let w = world().await;
    let claim = attempt(&w, "no-job").await;
    pin(&w, &claim, None).await;
    assert!(record(&w, &claim, &reported(10, 1)).await);

    let stored = row(&w, &claim).await;
    assert_eq!(stored.billing_mode, "api_key");
    assert_eq!(stored.role.as_deref(), Some("developer"), "of the profile");
    assert_eq!(
        (stored.pricing_revision, stored.estimate_usd_micros),
        (None, None),
        "no prices are published"
    );
    let charges = "SELECT count(*) FROM olympus.job_charge WHERE attempt_id=$1";
    assert_eq!(
        count(&w, charges, claim.attempt_id.as_uuid()).await,
        0,
        "no share"
    );
}

#[tokio::test]
async fn attempt_over_max_tokens_is_recorded() {
    let w = world().await;
    // Cache counts are not part of the limit.
    let over = |input, output| {
        let mut usage = reported(input, output);
        usage.usage = Usage::Reported {
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: Some(500),
            cache_write_tokens: Some(500),
        };
        usage
    };
    for (key, output, expected) in [("at-limit", 40, None), ("over-limit", 41, Some("tokens"))] {
        let claim = attempt(&w, key).await;
        pin(&w, &claim, Some(100)).await;
        assert!(record(&w, &claim, &over(60, output)).await);
        assert_eq!(
            row(&w, &claim).await.exhaustion.as_deref(),
            expected,
            "{key}"
        );
    }
}

#[tokio::test]
async fn huge_counts_still_trip_the_budget() {
    const LIMIT: i64 = 1_000_000_000_000;
    let w = world().await;
    publish_prices(&w).await;
    let first = attempt(&w, "huge").await;
    w.commit(first.clone(), StepResult::Succeeded).await;
    let second = w.claim("analysis").await;
    assert_eq!(second.run_id, first.run_id);

    let endless = AttemptUsage {
        model: MODEL.into(),
        usage: Usage::Reported {
            input_tokens: u64::MAX,
            output_tokens: u64::MAX,
            cache_read_tokens: Some(u64::MAX),
            cache_write_tokens: Some(u64::MAX),
        },
        turn_count: u32::MAX,
        complete: true,
    };
    for claim in [&first, &second] {
        assert!(record(&w, claim, &endless).await);
        let stored = row(&w, claim).await;
        assert_eq!(
            (
                stored.input_tokens,
                stored.output_tokens,
                stored.cache_read_tokens,
                stored.cache_write_tokens,
                stored.turn_count,
                stored.complete,
                stored.estimate_usd_micros,
            ),
            (
                Some(LIMIT),
                Some(LIMIT),
                Some(LIMIT),
                Some(LIMIT),
                i32::MAX,
                false,
                Some(22_050_000_000_000),
            )
        );
    }

    let gate = ledger(&w)
        .check_run_tokens(&actor(), &job_ids(&second), 3_500)
        .await
        .expect("check the budget");
    assert!(matches!(
        gate,
        TokenGate::Exhausted {
            reported_tokens: 4_000_000_000_000
        }
    ));
}
