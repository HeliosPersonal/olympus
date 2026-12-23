//! AC-09 usage, the token budget and quota-parked time through the steps of the delivery
//! (agent-delivery T9). The transcripts are written by the fake cluster.

use chrono::TimeDelta;
use olympus_app::{
    execution::Claim,
    profiles::RoleProfiles,
    tasks::{TaskBoard, TaskError},
    usage::ProviderAdmin,
};
use olympus_domain::{
    profiles::{NewProfile, ProfileBudget},
    usage::parse_price_list,
    workflow::{failure::FailureClass, roles::Role, step_result::StepResult},
};
use olympus_postgres::{
    profiles::PgRoleProfiles, usage::PgProviderAccounts, workflow::timers::fire_due,
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    cluster::{Act, End, TRANSCRIPT_MEDIA},
    support::{Delivery, MODEL, Run, actor, blocked},
};

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct UsageRow {
    role: Option<String>,
    billing_mode: String,
    complete: bool,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
}

async fn usage_rows(delivery: &Delivery, run: Run) -> Vec<UsageRow> {
    sqlx::query_as(
        "SELECT role,billing_mode,complete,input_tokens,output_tokens FROM olympus.attempt_usage \
         WHERE run_id=$1 ORDER BY recorded_at,attempt_id",
    )
    .bind(run.id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the usage")
}

async fn exhaustions(delivery: &Delivery, run: Run) -> Vec<Option<String>> {
    sqlx::query_scalar("SELECT exhaustion FROM olympus.job_charge WHERE run_id=$1")
        .bind(run.id.as_uuid())
        .fetch_all(&delivery.world.db.admin)
        .await
        .expect("read the charges")
}

async fn exhausted_events(delivery: &Delivery) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM olympus.audit_event WHERE event_name='usage.budget.exhausted'",
    )
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("count the events")
}

/// The next revision of the profile of `role`, with this token limit for a run.
async fn limit_run_tokens(delivery: &Delivery, role: Role, max_run_tokens: u64) {
    let profiles = PgRoleProfiles::new(delivery.world.db.app.clone(), delivery.world.clock.clone());
    let latest = profiles
        .latest(delivery.project(), role.as_str())
        .await
        .unwrap_or_else(|_| panic!("read the profile"))
        .expect("a published profile")
        .profile;
    let limited = NewProfile {
        budget: ProfileBudget {
            max_run_tokens: Some(max_run_tokens),
            ..latest.budget
        },
        ..latest
    };
    profiles
        .publish(&actor(), limited)
        .await
        .unwrap_or_else(|_| panic!("publish the profile"));
}

/// The Job reports the usage of this transcript instead of the standard one.
fn reporting(transcript: Vec<u8>) -> Act {
    Act::uploads(move |uploads| {
        let upload = uploads
            .iter_mut()
            .find(|upload| upload.media_type == TRANSCRIPT_MEDIA)
            .expect("a transcript");
        upload.bytes = transcript;
    })
}

fn success_fixture() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/agent-clients/claude/success.jsonl"
    ))
    .expect("read the fixture")
}

/// A new run and the claim of its first step.
async fn context(delivery: &Delivery, run: Run) -> Claim {
    let claim = delivery.claim(run).await;
    assert_eq!(claim.node_key, "context");
    claim
}

fn exit(code: i32, message: Option<String>) -> Act {
    Act::ending(End::Exit { code, message })
}

fn fails_without_transcript() -> Act {
    Act::uploads(|uploads| uploads.retain(|upload| upload.media_type != TRANSCRIPT_MEDIA)).and_end(
        End::Exit {
            code: 1,
            message: None,
        },
    )
}

#[tokio::test]
async fn failed_jobs_record_usage() {
    let delivery = Delivery::new().await;
    // The turn limit first: a quota outcome parks the one account.
    let reset = (delivery.world.now() + TimeDelta::hours(1)).to_rfc3339();
    let quota = Some(json!({"reset_at": reset}).to_string());
    for (code, message, exhaustion) in [(15, None, "turns"), (11, quota, "quota")] {
        let run = delivery.start_run().await;
        let claim = context(&delivery, run).await;
        delivery.cluster.script(Role::Explorer, exit(code, message));

        let outcome = delivery.step(&claim).await;

        assert_ne!(outcome.result, StepResult::Succeeded, "{exhaustion}");
        assert_eq!(delivery.all_jobs(run), 1, "{exhaustion}");
        assert_eq!(
            usage_rows(&delivery, run).await,
            [UsageRow {
                role: Some("explorer".into()),
                billing_mode: "subscription".into(),
                complete: false,
                input_tokens: Some(200),
                output_tokens: Some(20),
            }],
            "{exhaustion}"
        );
        assert_eq!(
            exhaustions(&delivery, run).await,
            [Some(exhaustion.to_owned())]
        );
    }
}

#[tokio::test]
async fn job_without_usage_is_incomplete() {
    let delivery = Delivery::new().await;
    limit_run_tokens(&delivery, Role::Explorer, 1_000_000).await;
    let run = delivery.start_run().await;
    let claim = context(&delivery, run).await;
    // The Job fails and leaves no transcript.
    delivery
        .cluster
        .script(Role::Explorer, fails_without_transcript());

    let outcome = delivery.step(&claim).await;

    assert!(
        matches!(
            outcome.result,
            StepResult::Failed {
                class: FailureClass::Transient,
                ..
            }
        ),
        "{:?}",
        outcome.result
    );
    assert_eq!(exhaustions(&delivery, run).await, [None]);
    assert!(usage_rows(&delivery, run).await.is_empty());
    assert_eq!(delivery.count_kind(run, "usage_unverified").await, 0);

    // The retry counts the earlier Job as incomplete and goes on.
    let next = context(&delivery, run).await;
    assert_eq!(delivery.step(&next).await.result, StepResult::Succeeded);
    assert_eq!(delivery.all_jobs(run), 2);
    assert_eq!(delivery.count_kind(run, "usage_unverified").await, 1);
    assert_eq!(usage_rows(&delivery, run).await.len(), 1);
}

#[tokio::test]
async fn usage_failure_keeps_result() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = context(&delivery, run).await;
    *delivery.faults.lose_usage.lock().expect("fault") = true;

    let outcome = delivery.step(&claim).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.all_jobs(run), 1);
    assert_eq!(delivery.job_rows(run, Role::Explorer).await, ["succeeded"]);
    assert!(usage_rows(&delivery, run).await.is_empty());
    assert_eq!(exhaustions(&delivery, run).await, [None]);
    assert!(
        !*delivery.faults.lose_usage.lock().expect("fault"),
        "the usage was never written"
    );

    // A budget that cannot be read is not a passed budget.
    limit_run_tokens(&delivery, Role::Analyst, 1_000_000).await;
    *delivery.faults.lose_token_check.lock().expect("fault") = true;
    let claim = delivery.claim(run).await;
    assert_eq!(claim.node_key, "analysis");
    let outcome = delivery.step(&claim).await;
    assert!(
        matches!(
            outcome.result,
            StepResult::Failed {
                class: FailureClass::Transient,
                ..
            }
        ),
        "{:?}",
        outcome.result
    );
    assert_eq!(delivery.all_jobs(run), 1);
}

#[tokio::test]
async fn token_budget_stops_before_the_job() {
    let delivery = Delivery::new().await;
    // The explorer's Job reports 3000 input and 500 output tokens.
    for (limit, refused) in [(3_501, false), (3_500, true)] {
        limit_run_tokens(&delivery, Role::Analyst, limit).await;
        let run = delivery.start_run().await;
        let claim = context(&delivery, run).await;
        delivery
            .cluster
            .script(Role::Explorer, reporting(success_fixture()));
        assert_eq!(delivery.step(&claim).await.result, StepResult::Succeeded);
        let claim = delivery.claim(run).await;
        assert_eq!(claim.node_key, "analysis");

        let outcome = delivery.step(&claim).await;

        if !refused {
            assert_eq!(outcome.result, StepResult::Succeeded);
            assert_eq!(delivery.all_jobs(run), 2);
            assert_eq!(exhausted_events(&delivery).await, 0);
            continue;
        }
        assert_eq!(outcome.result, blocked("budget_exhausted"));
        assert_eq!(delivery.all_jobs(run), 1);
        assert!(delivery.job_rows(run, Role::Analyst).await.is_empty());
        assert_eq!(
            delivery.run_state(run).await,
            ("blocked".to_owned(), Some("budget_exhausted".to_owned()))
        );
        assert_eq!(exhausted_events(&delivery).await, 1);
        // The engine adds its own `budget_exhausted` finding without a detail.
        let limited = delivery
            .findings(run)
            .await
            .into_iter()
            .filter(|found| found.kind == "budget_exhausted")
            .filter(|found| found.detail == json!({"limit": "tokens"}))
            .count();
        assert_eq!(limited, 1);
        let rerun = delivery
            .board()
            .rerun(delivery.project(), run.id, "analysis", &actor())
            .await;
        assert!(matches!(rerun, Err(TaskError::NotRerunnable)), "{rerun:?}");
        delivery.assert_nothing_to_claim(run).await;
    }
}

#[tokio::test]
async fn parked_run_resumes_within_wall_budget() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = context(&delivery, run).await;
    // The quota comes back after the 4 hours of the wall budget.
    let reset = (delivery.world.now() + TimeDelta::hours(5)).to_rfc3339();
    delivery.cluster.script(
        Role::Explorer,
        exit(11, Some(json!({"reset_at": reset}).to_string())),
    );
    delivery.step(&claim).await;
    assert_eq!(delivery.run_state(run).await.0, "blocked");

    delivery.world.advance(5 * HOUR);
    let fired = fire_due(&delivery.world.db.app, delivery.world.clock.as_ref(), 100)
        .await
        .expect("fire the timer");
    assert_eq!(fired.len(), 1);
    let next = context(&delivery, run).await;
    let outcome = delivery.step(&next).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Explorer), 2);
}

/// Makes the run `age` seconds old, with one quota park over all of that time.
async fn age_parked_run(delivery: &Delivery, claim: &Claim, age: i64) {
    let now = delivery.world.now();
    let created = now - TimeDelta::seconds(age);
    sqlx::query("UPDATE olympus.run SET created_at=$2 WHERE id=$1")
        .bind(claim.run_id.as_uuid())
        .bind(created)
        .execute(&delivery.world.db.admin)
        .await
        .expect("age the run");
    sqlx::query(
        "INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,state,fired_at,\
         created_at) VALUES ($1,$2,$3,$4,'retry',$5,'fired',$5,$6)",
    )
    .bind(Uuid::now_v7())
    .bind(claim.project_id.as_uuid())
    .bind(claim.run_id.as_uuid())
    .bind(claim.step_id.as_uuid())
    .bind(now)
    .bind(created)
    .execute(&delivery.world.db.admin)
    .await
    .expect("insert the park");
}

#[tokio::test]
async fn quota_credit_cap_ends_exhausted() {
    let delivery = Delivery::new().await;
    // Only 7 days are credited against the 4 hours of the wall budget.
    for (age, expected, jobs) in [
        (8 * DAY, blocked("budget_exhausted"), 0),
        (7 * DAY + HOUR, StepResult::Succeeded, 1),
    ] {
        let run = delivery.start_run().await;
        let claim = context(&delivery, run).await;
        age_parked_run(&delivery, &claim, age).await;

        let outcome = delivery.step(&claim).await;

        assert_eq!(outcome.result, expected, "{age}");
        assert_eq!(delivery.all_jobs(run), jobs, "{age}");
    }
}

#[tokio::test]
async fn money_budget_never_stops_a_subscription() {
    let delivery = Delivery::new().await;
    let prices = parse_price_list(&json!({MODEL: {
        "input": 3_000_000, "output": 15_000_000,
        "cache_read": 300_000, "cache_write": 3_750_000
    }}))
    .expect("a price list");
    PgProviderAccounts::new(delivery.world.db.app.clone(), delivery.world.clock.clone())
        .publish_pricing(&actor(), &delivery.world.slug, prices)
        .await
        .expect("publish the prices");
    let run = delivery.start_run_costing(1).await;
    let claim = context(&delivery, run).await;
    assert_eq!(delivery.step(&claim).await.result, StepResult::Succeeded);
    let estimate: i64 =
        sqlx::query_scalar("SELECT estimate_usd_micros FROM olympus.attempt_usage WHERE run_id=$1")
            .bind(run.id.as_uuid())
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("the priced usage");
    assert_eq!(estimate, 900, "more than the money budget");

    let claim = delivery.claim(run).await;
    assert_eq!(claim.node_key, "analysis");
    let outcome = delivery.step(&claim).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Analyst), 1);
}

#[tokio::test]
async fn usage_rows_hold_no_secrets() {
    const SENTINEL: &str = "SENTINEL-usage-secret-0123456789";
    let delivery = Delivery::new().await;
    delivery.world.registry.register("fixture", SENTINEL);
    let run = delivery.start_run().await;
    let claim = context(&delivery, run).await;
    let message = json!({
        "type": "assistant",
        "message": {
            "id": "msg_01",
            "model": format!("claude-{SENTINEL}"),
            "content": [{"type": "text", "text": format!("the value is {SENTINEL}")}],
            "usage": {"input_tokens": 7, "output_tokens": 3}
        },
        "parent_tool_use_id": null
    });
    let lines = [
        json!({"type": "system", "subtype": "init", "mcp_servers": [],
               "model": format!("claude-{SENTINEL}")}),
        message,
        json!({"type": "result", "subtype": "success", "is_error": false,
               "result": SENTINEL, "usage": {"input_tokens": 7, "output_tokens": 3}}),
    ];
    let transcript: String = lines.iter().map(|line| format!("{line}\n")).collect();
    delivery
        .cluster
        .script(Role::Explorer, reporting(transcript.into_bytes()));

    assert_eq!(delivery.step(&claim).await.result, StepResult::Succeeded);

    assert_eq!(usage_rows(&delivery, run).await.len(), 1);
    for table in ["attempt_usage", "job_charge", "audit_event"] {
        let holding: i64 = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM olympus.{table} t WHERE t::text LIKE '%' || $1 || '%'"
        ))
        .bind(SENTINEL)
        .fetch_one(&delivery.world.db.admin)
        .await
        .expect("search the table");
        assert_eq!(holding, 0, "{table}");
    }

    // A model name is cut to what the column holds.
    let run = delivery.start_run().await;
    let claim = context(&delivery, run).await;
    delivery.cluster.script(
        Role::Explorer,
        Act::work(|work| work.model = "m".repeat(300)),
    );
    assert_eq!(delivery.step(&claim).await.result, StepResult::Succeeded);
    let model: String =
        sqlx::query_scalar("SELECT model FROM olympus.attempt_usage WHERE run_id=$1")
            .bind(run.id.as_uuid())
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("the model");
    assert_eq!(model, "m".repeat(200));
}
