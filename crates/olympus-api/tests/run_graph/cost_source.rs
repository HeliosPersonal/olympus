//! AC-09 the cost read from recorded usage and charges (agent-delivery T9): per pull request,
//! run and task, with the labels, and the read that the owner channel uses.

use axum::http::StatusCode;
use olympus_app::{
    agent_jobs::ports::{DeferReason, JobLedger, JobState},
    cost::{CostSource, RunCost},
    execution::Claim,
    usage::AttemptUsage,
};
use olympus_domain::{
    agent_contract::Usage,
    agent_jobs::AttemptOutcome,
    ids::{RunId, TaskId},
    workflow::{roles::Role, step_result::StepResult},
};
use olympus_postgres::usage::{PgCostSource, run_usd_micros};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    support::{OWNER, REVISION, World},
    usage_support::{
        actor, attempt, charged_job, open_jobs, publish_prices, publish_prices_times, record,
        reported, start_job, within, world,
    },
};

const FEE: Option<u64> = Some(30_000_000);

fn source(w: &World) -> PgCostSource {
    PgCostSource::new(w.db.app.clone())
}

async fn run_cost(w: &World, run: RunId) -> Option<RunCost> {
    source(w)
        .run_cost(w.main, run)
        .await
        .expect("read the run cost")
}

async fn whole(w: &World, run: RunId) -> Option<i64> {
    run_usd_micros(&w.db.app, w.main, run)
        .await
        .expect("read the whole run cost")
}

fn serialized<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

/// The amount and the breakdown of each task that has a cost.
async fn task_cost(w: &World, task: TaskId) -> Option<(Option<u64>, Value)> {
    let mut costs = source(w)
        .task_costs(w.main, &[task])
        .await
        .expect("read the task cost");
    costs
        .remove(&task)
        .map(|cost| (cost.usd_micros, serialized(&cost.usage)))
}

/// A breakdown with nothing missing.
fn whole_breakdown(input: u64, output: u64, estimate: u64, share: u64) -> Value {
    json!({
        "input_tokens": input,
        "output_tokens": output,
        "api_equivalent_usd_micros": estimate,
        "allocated_share_usd_micros": share,
        "incomplete_attempts": 0,
        "unpriced_attempts": 0,
        "unshared_attempts": 0,
        "pricing_revisions": [1]
    })
}

async fn job_with_usage(w: &World, grant: Uuid, claim: &Claim, role: Role, tokens: (u64, u64)) {
    charged_job(w, grant, claim, role).await;
    assert!(record(w, claim, &reported(tokens.0, tokens.1)).await);
}

/// The next step of the run of `claim`, after `claim` succeeded.
async fn next(w: &World, claim: Claim, node: &str) -> Claim {
    w.commit(claim, StepResult::Succeeded).await;
    w.claim(node).await
}

async fn insert_pull_request(w: &World, run: RunId, role: &str, number: i32) {
    let sha = "a".repeat(40);
    sqlx::query(
        "INSERT INTO olympus.pull_request (id,project_id,run_id,role,repository,number,url,\
         head_ref,base_ref,head_sha,state,check_state,review_state,flagged_paths,\
         flagged_head_sha,provider_updated_at,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,'acme/widgets',$5,$6,$7,'main',$8,'open','none','none','{}',$8,\
         now(),now(),now())",
    )
    .bind(Uuid::now_v7())
    .bind(w.main.as_uuid())
    .bind(run.as_uuid())
    .bind(role)
    .bind(number)
    .bind(format!("https://github.com/acme/widgets/pull/{number}"))
    .bind(format!("olympus/{role}-{number}"))
    .bind(sha)
    .execute(&w.db.admin)
    .await
    .expect("insert the pull request");
}

fn pull_request(number: i32, usd_micros: u64, usage: Value) -> Value {
    json!({
        "number": number,
        "url": format!("https://github.com/acme/widgets/pull/{number}"),
        "usd_micros": usd_micros,
        "usage": usage
    })
}

/// The owner's JSON of `tail` under the main project, with the default wiring.
async fn read(w: &World, tail: &str) -> Value {
    let router = w.router(None);
    let reply = w
        .get(&router, &World::uri(w.main, tail), Some(OWNER), None)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    reply.json
}

#[tokio::test]
async fn cost_per_pull_request() {
    within("the test", async {
        let w = world().await;
        publish_prices(&w).await;
        let grant = open_jobs(&w, FEE).await;
        let (task, run_id) = w.running("Cost", "cost-first").await;
        let task_id = TaskId(Uuid::parse_str(&task).expect("a task id"));

        // Two developer Jobs, one of the Oracle and one of QA.
        let claim = w.claim("context").await;
        let run = claim.run_id;
        job_with_usage(&w, grant, &claim, Role::Developer, (1_000, 100)).await;
        let claim = next(&w, claim, "analysis").await;
        job_with_usage(&w, grant, &claim, Role::Developer, (2_000, 200)).await;
        let developer = next(&w, claim, "developer").await;
        let qa = w.claim("qa").await;
        job_with_usage(&w, grant, &developer, Role::Oracle, (4_000, 400)).await;
        job_with_usage(&w, grant, &qa, Role::Qa, (5_000, 500)).await;
        for (role, number) in [("integration", 9), ("developer", 7), ("qa", 8)] {
            insert_pull_request(&w, run, role, number).await;
        }

        let run_total = whole_breakdown(12_000, 1_200, 54_000, 120_000);
        let pulls = json!([
            pull_request(7, 13_500, whole_breakdown(3_000, 300, 13_500, 60_000)),
            pull_request(8, 22_500, whole_breakdown(5_000, 500, 22_500, 30_000)),
            pull_request(9, 54_000, run_total.clone()),
        ]);
        let cost = run_cost(&w, run).await.expect("a run cost");
        assert_eq!(cost.run_usd_micros, Some(54_000));
        assert_eq!(serialized(&cost.usage), run_total);
        assert_eq!(serialized(&cost.pull_requests), pulls);
        println!(
            "cost_per_pull_request: run {} pull requests {pulls}",
            serialized(&cost.usage)
        );

        // Another run of the same task adds to the task, not to the first run.
        sqlx::query("UPDATE olympus.run SET status='cancelled' WHERE id=$1")
            .bind(run.as_uuid())
            .execute(&w.db.admin)
            .await
            .expect("end the run");
        let (status, body) = w
            .write(
                &World::uri(w.main, &format!("/tasks/{task}/start")),
                Some("cost-second"),
                json!({"expected_task_revision":2,"source_revision":REVISION}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let claim = w.claim("context").await;
        assert_ne!(claim.run_id, run);
        job_with_usage(&w, grant, &claim, Role::Developer, (100, 10)).await;
        // A pull request of a role without a Job has no cost.
        insert_pull_request(&w, claim.run_id, "qa", 10).await;
        let second = run_cost(&w, claim.run_id).await.expect("a run cost");
        assert_eq!(second.run_usd_micros, Some(450));
        assert_eq!(
            serialized(&second.pull_requests),
            json!([{
                "number": 10,
                "url": "https://github.com/acme/widgets/pull/10",
                "usd_micros": null
            }])
        );
        let task_total = whole_breakdown(12_100, 1_210, 54_450, 150_000);
        assert_eq!(
            task_cost(&w, task_id).await,
            Some((Some(54_450), task_total.clone()))
        );
        println!("cost_per_pull_request: task {task_total}");

        // The default wiring of the API reads the same figures.
        let graph = read(&w, &format!("/runs/{run_id}/graph")).await;
        assert_eq!(
            graph["cost"],
            json!({
                "task_usd_micros": 54_450,
                "run_usd_micros": 54_000,
                "pull_requests": pulls,
                "task_usage": task_total,
                "run_usage": run_total
            })
        );
        let got = read(&w, &format!("/tasks/{task}")).await;
        assert_eq!(got["task"]["cost_usd_micros"], 54_450);
        assert_eq!(got["task"]["cost_usage"], task_total);

        // Another project reads nothing of it.
        let other = source(&w)
            .run_cost(w.other, run)
            .await
            .expect("read the run cost");
        assert!(other.is_none());
        let other = source(&w)
            .task_costs(w.other, &[task_id])
            .await
            .expect("read the task cost");
        assert!(other.is_empty());

        // A run without usage has no cost, whatever pull requests it has.
        let (idle_task, idle_run) = w.running("Idle", "cost-idle").await;
        let idle = RunId::from_uuid(Uuid::parse_str(&idle_run).expect("a run id"));
        insert_pull_request(&w, idle, "integration", 11).await;
        assert!(run_cost(&w, idle).await.is_none());
        let graph = read(&w, &format!("/runs/{idle_run}/graph")).await;
        assert_eq!(
            graph["cost"],
            json!({"task_usd_micros":null,"run_usd_micros":null,"pull_requests":[]})
        );
        let got = read(&w, &format!("/tasks/{idle_task}")).await;
        assert_eq!(got["task"].get("cost_usd_micros"), Some(&Value::Null));
        assert_eq!(got["task"].get("cost_usage"), None);
    })
    .await;
}

#[tokio::test]
async fn subscription_usage_is_never_billed() {
    within("the test", async {
        let w = world().await;
        publish_prices(&w).await;
        let grant = open_jobs(&w, FEE).await;
        let (_, run_id) = w.running("Subscription", "billed").await;
        let claim = w.claim("context").await;
        job_with_usage(&w, grant, &claim, Role::Developer, (1_000, 100)).await;

        let mode: String = sqlx::query_scalar(
            "SELECT billing_mode FROM olympus.attempt_usage WHERE attempt_id=$1",
        )
        .bind(claim.attempt_id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .expect("read the billing mode");
        assert_eq!(mode, "subscription");
        let cost = run_cost(&w, claim.run_id).await.expect("a run cost");
        // These eight fields and no billed one.
        assert_eq!(
            serialized(&cost.usage),
            whole_breakdown(1_000, 100, 4_500, 30_000)
        );
        let graph = read(&w, &format!("/runs/{run_id}/graph")).await;
        let text = graph["cost"].to_string();
        assert!(text.contains("allocated_share_usd_micros"), "{text}");
        assert!(!text.contains("billed"), "{text}");
    })
    .await;
}

#[tokio::test]
async fn price_change_keeps_history() {
    within("the test", async {
        let w = world().await;
        publish_prices(&w).await;
        // The tokens of the recorded success fixture: 17 985 micros at the first prices.
        let usage = |model: &str| AttemptUsage {
            model: model.into(),
            usage: Usage::Reported {
                input_tokens: 3_000,
                output_tokens: 500,
                cache_read_tokens: Some(1_200),
                cache_write_tokens: Some(300),
            },
            turn_count: 3,
            complete: true,
        };
        let first = attempt(&w, "price").await;
        assert!(record(&w, &first, &usage("claude-sonnet-5")).await);
        publish_prices_times(&w, 2).await;
        let second = next(&w, first.clone(), "analysis").await;
        assert!(record(&w, &second, &usage("claude-sonnet-5")).await);

        let stored = async |claim: &Claim| -> (Option<i32>, Option<i64>) {
            sqlx::query_as(
                "SELECT pricing_revision,estimate_usd_micros FROM olympus.attempt_usage \
             WHERE attempt_id=$1",
            )
            .bind(claim.attempt_id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .expect("read the estimate")
        };
        assert_eq!(stored(&first).await, (Some(1), Some(17_985)));
        assert_eq!(stored(&second).await, (Some(2), Some(35_970)));
        let cost = run_cost(&w, first.run_id).await.expect("a run cost");
        assert_eq!(cost.run_usd_micros, Some(53_955));
        assert_eq!(serialized(&cost.usage)["pricing_revisions"], json!([1, 2]));
        assert_eq!(serialized(&cost.usage)["unpriced_attempts"], 0);

        let third = next(&w, second, "developer").await;
        assert!(record(&w, &third, &usage("claude-unlisted")).await);
        assert_eq!(stored(&third).await, (None, None));
        let cost = run_cost(&w, first.run_id).await.expect("a run cost");
        assert_eq!(cost.run_usd_micros, Some(53_955));
        assert_eq!(serialized(&cost.usage)["unpriced_attempts"], 1);
    })
    .await;
}

#[tokio::test]
async fn cluster_quota_deferral_is_not_counted() {
    within("the test", async {
        let w = world().await;
        publish_prices(&w).await;
        let grant = open_jobs(&w, FEE).await;
        // What the runner does when the cluster refuses the Job: the close charges the row, then
        // the step is put back.
        let defer = async |claim: &Claim| {
            let (jobs, _) = start_job(&w, grant, claim, Role::Developer, JobState::Uncertain).await;
            jobs.finish(&actor(), claim.attempt_id, &AttemptOutcome::Deleted)
                .await
                .expect("close the Job");
            let deferred = jobs
                .defer(&actor(), claim, DeferReason::ClusterQuota)
                .await
                .expect("defer");
            assert!(deferred);
            let charges: i64 =
                sqlx::query_scalar("SELECT count(*) FROM olympus.job_charge WHERE attempt_id=$1")
                    .bind(claim.attempt_id.as_uuid())
                    .fetch_one(&w.db.admin)
                    .await
                    .expect("count the charges");
            assert_eq!(charges, 1);
        };

        let only = attempt(&w, "deferred-only").await;
        defer(&only).await;
        assert!(run_cost(&w, only.run_id).await.is_none());
        assert_eq!(whole(&w, only.run_id).await, None);

        let claim = attempt(&w, "deferred-second").await;
        job_with_usage(&w, grant, &claim, Role::Developer, (1_000, 100)).await;
        let refused = next(&w, claim.clone(), "analysis").await;
        defer(&refused).await;
        let cost = run_cost(&w, claim.run_id).await.expect("a run cost");
        assert_eq!(
            serialized(&cost.usage),
            whole_breakdown(1_000, 100, 4_500, 30_000)
        );
        assert_eq!(whole(&w, claim.run_id).await, Some(4_500));
    })
    .await;
}

#[tokio::test]
async fn run_usd_micros_matches_cost_source() {
    within("the test", async {
        let w = world().await;
        publish_prices(&w).await;
        let first = attempt(&w, "whole").await;
        assert!(record(&w, &first, &reported(1_000, 100)).await);
        let second = next(&w, first.clone(), "analysis").await;
        assert!(record(&w, &second, &reported(2_000, 200)).await);

        let cost = run_cost(&w, first.run_id).await.expect("a run cost");
        assert_eq!(cost.run_usd_micros, Some(13_500));
        assert_eq!(whole(&w, first.run_id).await, Some(13_500));
    })
    .await;
}

#[tokio::test]
async fn run_usd_micros_all_unknown_is_none() {
    within("the test", async {
        let w = world().await;
        publish_prices(&w).await;
        let grant = open_jobs(&w, None).await;
        let amount = async |run: RunId| run_cost(&w, run).await.map(|cost| cost.run_usd_micros);
        // A run of one priced, complete attempt, and the claim of its next step.
        let priced = async |key: &str| {
            let first = attempt(&w, key).await;
            assert!(record(&w, &first, &reported(1_000, 100)).await);
            next(&w, first, "analysis").await
        };

        // Only unknown turns.
        let unknown = attempt(&w, "unknown").await;
        let usage = AttemptUsage {
            model: "claude-sonnet-5".into(),
            usage: Usage::Unknown,
            turn_count: 1,
            complete: false,
        };
        assert!(record(&w, &unknown, &usage).await);
        assert_eq!(whole(&w, unknown.run_id).await, None);
        assert_eq!(amount(unknown.run_id).await, Some(None));

        // One incomplete Job among priced ones: without a usage row, then with a lower bound.
        let claim = priced("unrecorded").await;
        charged_job(&w, grant, &claim, Role::Developer).await;
        assert_eq!(whole(&w, claim.run_id).await, None);
        assert_eq!(amount(claim.run_id).await, Some(Some(4_500)));
        let claim = priced("lower-bound").await;
        let mut lower = reported(1_000, 100);
        lower.complete = false;
        assert!(record(&w, &claim, &lower).await);
        assert_eq!(whole(&w, claim.run_id).await, None);
        assert_eq!(amount(claim.run_id).await, Some(Some(9_000)));

        // An unpriced model.
        let claim = priced("unpriced").await;
        let mut unlisted = reported(1_000, 100);
        unlisted.model = "claude-unlisted".into();
        assert!(record(&w, &claim, &unlisted).await);
        assert_eq!(whole(&w, claim.run_id).await, None);
        assert_eq!(amount(claim.run_id).await, Some(Some(4_500)));

        // No usage.
        let idle = attempt(&w, "no-usage").await;
        assert_eq!(whole(&w, idle.run_id).await, None);
        assert_eq!(amount(idle.run_id).await, None);

        // Another project.
        let claim = attempt(&w, "foreign").await;
        assert!(record(&w, &claim, &reported(1_000, 100)).await);
        assert_eq!(whole(&w, claim.run_id).await, Some(4_500));
        let foreign = run_usd_micros(&w.db.app, w.other, claim.run_id)
            .await
            .expect("read the whole run cost");
        assert_eq!(foreign, None);
    })
    .await;
}
