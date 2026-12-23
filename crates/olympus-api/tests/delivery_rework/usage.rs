//! AC-09 usage, the token budget and quota-parked time through the steps of the delivery
//! (agent-delivery T9). The transcripts are written by the fake cluster.

use chrono::TimeDelta;
use olympus_app::{
    tasks::{TaskBoard, TaskError},
    usage::ProviderAdmin,
};
use olympus_domain::{
    usage::parse_price_list,
    workflow::{failure::FailureClass, roles::Role, step_result::StepResult},
};
use olympus_postgres::{usage::PgProviderAccounts, workflow::timers::fire_due};
use serde_json::json;

use crate::{
    cluster::{Act, End},
    support::{Delivery, MODEL, actor, blocked, within},
    usage_support::{
        UsageRow, age_parked_run, context, exhausted_events, exhaustions, exit,
        fails_without_transcript, limit_run_tokens, reporting, success_fixture, usage_rows,
    },
};

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;

#[tokio::test]
async fn failed_jobs_record_usage() {
    let delivery = Delivery::new().await;
    within("the test", async {
        // The turn limit first: a quota outcome parks the one account.
        let reset = (delivery.world.now() + TimeDelta::hours(1)).to_rfc3339();
        let quota = Some(json!({"reset_at": reset}).to_string());
        for (code, message, exhaustion) in [(15, None, "turns"), (11, quota, "quota")] {
            let run = delivery.start_run().await;
            let claim = context(&delivery, run).await;
            let act = reporting(success_fixture()).and_end(End::Exit { code, message });
            delivery.cluster.script(Role::Explorer, act);

            let outcome = delivery.step(&claim).await;

            assert_ne!(outcome.result, StepResult::Succeeded, "{exhaustion}");
            assert_eq!(delivery.all_jobs(run), 1, "{exhaustion}");
            assert_eq!(
                usage_rows(&delivery, run).await,
                [UsageRow {
                    role: Some("explorer".into()),
                    billing_mode: "subscription".into(),
                    complete: false,
                    input_tokens: Some(3_000),
                    output_tokens: Some(500),
                    cache_read_tokens: Some(1_200),
                    cache_write_tokens: Some(300),
                }],
                "{exhaustion}"
            );
            assert_eq!(
                exhaustions(&delivery, run).await,
                [Some(exhaustion.to_owned())]
            );
        }
    })
    .await;
}

#[tokio::test]
async fn job_without_usage_is_incomplete() {
    let delivery = Delivery::new().await;
    within("the test", async {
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
    })
    .await;
}

#[tokio::test]
async fn usage_failure_keeps_result() {
    let delivery = Delivery::new().await;
    within("the test", async {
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
    })
    .await;
}

#[tokio::test]
async fn token_budget_stops_before_the_job() {
    let delivery = Delivery::new().await;
    within("the test", async {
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
    })
    .await;
}

#[tokio::test]
async fn parked_run_resumes_within_wall_budget() {
    let delivery = Delivery::new().await;
    within("the test", async {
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
    })
    .await;
}

#[tokio::test]
async fn quota_credit_cap_ends_exhausted() {
    let delivery = Delivery::new().await;
    within("the test", async {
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
    })
    .await;
}

#[tokio::test]
async fn money_budget_never_stops_a_subscription() {
    let delivery = Delivery::new().await;
    within("the test", async {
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
        let estimate: i64 = sqlx::query_scalar(
            "SELECT estimate_usd_micros FROM olympus.attempt_usage WHERE run_id=$1",
        )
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
    })
    .await;
}

#[tokio::test]
async fn usage_rows_hold_no_secrets() {
    const SENTINEL: &str = "SENTINEL-usage-secret-0123456789";
    let delivery = Delivery::new().await;
    within("the test", async {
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
    })
    .await;
}
