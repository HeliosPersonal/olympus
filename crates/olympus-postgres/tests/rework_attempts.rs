//! AC-08 attempts of a new iteration, the run reason of an exhausted budget and the rework
//! tables (agent-delivery T8).

mod stranded;

use chrono::Duration;
use olympus_app::{
    agent_jobs::ports::{DeferReason, JobLedger},
    tasks::{TaskBoard, TaskError},
};
use olympus_domain::{
    domain::actor::Actor,
    ids::ProjectId,
    workflow::{failure::FailureClass, step_result::StepResult},
};
use olympus_postgres::{
    PgTaskBoard,
    agent_jobs::PgJobLedger,
    storage::schema::{APPEND_ONLY_TABLES, MUTABLE_TABLES},
};
use serde_json::json;
use sqlx::PgConnection;
use stranded::{Node, World, owner};

fn agent(key: &'static str) -> Node {
    (key, "agent", json!({}))
}

fn gate(key: &'static str) -> Node {
    (key, "gate", json!({}))
}

fn over_budget() -> StepResult {
    StepResult::Rejected {
        reason: "budget_exhausted".into(),
    }
}

/// The iteration and `max_attempts` of the newest row of `node`.
async fn newest(world: &World, node: &str) -> (i32, i32) {
    sqlx::query_as("SELECT iteration,max_attempts FROM olympus.step WHERE run_id=$1 AND node_key=$2 ORDER BY iteration DESC LIMIT 1")
        .bind(world.run.0)
        .bind(node)
        .fetch_one(&world.db.admin)
        .await
        .expect("read the step")
}

/// Defers the only ready step until its row allows 40 attempts, then claims it once more.
async fn claim_after_deferrals(world: &World, node: &str) -> olympus_app::execution::Claim {
    let ledger = PgJobLedger::new(world.db.app.clone(), world.clock.clone());
    let actor = Actor::Orchestrator("worker".into());
    for _ in newest(world, node).await.1..40 {
        let claim = world.claim().await.expect("a ready step");
        assert_eq!(claim.node_key, node);
        let deferred = ledger
            .defer(&actor, &claim, DeferReason::ClusterQuota)
            .await
            .expect("defer");
        assert!(deferred);
        world.clock.advance(Duration::seconds(61));
    }
    let claim = world.claim().await.expect("a ready step");
    assert_eq!(claim.node_key, node);
    assert_eq!(newest(world, node).await.1, 40);
    claim
}

#[tokio::test]
async fn rework_takes_attempts_from_budget() {
    let world = World::start_with_rework(
        &[agent("implement"), agent("review"), gate("check")],
        &[("implement", "review"), ("review", "check")],
        &[("check", "implement", 3)],
    )
    .await;
    for node in ["implement", "review"] {
        let claim = claim_after_deferrals(&world, node).await;
        world.commit(&claim, StepResult::Succeeded).await;
    }
    let claim = claim_after_deferrals(&world, "check").await;
    world
        .commit(
            &claim,
            StepResult::GateFailed {
                reason: "developer".into(),
            },
        )
        .await;

    for node in ["implement", "review", "check"] {
        assert_eq!(newest(&world, node).await, (1, 3), "{node}");
    }
}

#[tokio::test]
async fn rerun_takes_attempts_from_budget() {
    let world = World::start(&[agent("implement")], &[]).await;
    // Another value than the steps started with, so that it can only come from the budget.
    sqlx::query(
        "UPDATE olympus.run SET budget=jsonb_set(budget,'{max_attempts_per_step}','5') WHERE id=$1",
    )
    .bind(world.run.0)
    .execute(&world.db.admin)
    .await
    .expect("set the budget");
    let claim = claim_after_deferrals(&world, "implement").await;
    world
        .commit(
            &claim,
            StepResult::Failed {
                class: FailureClass::Permanent,
                message: "broken".into(),
            },
        )
        .await;

    PgTaskBoard::new(world.db.app.clone(), world.clock.clone())
        .rerun(claim.project_id, world.run, "implement", &owner())
        .await
        .expect("rerun");

    assert_eq!(newest(&world, "implement").await, (1, 5));
}

#[tokio::test]
async fn budget_rejection_sets_run_reason() {
    let world = World::start(&[agent("implement")], &[]).await;
    let claim = world.claim().await.expect("a ready step");
    world.commit(&claim, over_budget()).await;

    assert_eq!(
        world.run_state().await,
        ("blocked".into(), Some("budget_exhausted".into()))
    );
    let findings: Vec<(String, String)> =
        sqlx::query_as("SELECT kind,severity::text FROM olympus.finding WHERE run_id=$1")
            .bind(world.run.0)
            .fetch_all(&world.db.admin)
            .await
            .expect("read the findings");
    assert_eq!(findings, [("budget_exhausted".into(), "blocking".into())]);
    let board = PgTaskBoard::new(world.db.app.clone(), world.clock.clone());
    let refused = board
        .rerun(claim.project_id, world.run, "implement", &owner())
        .await;
    assert!(
        matches!(refused, Err(TaskError::NotRerunnable)),
        "{refused:?}"
    );
    assert_eq!(newest(&world, "implement").await.0, 0);
}

#[tokio::test]
async fn budget_rejection_while_parked_keeps_step_rejected() {
    let world = World::start(&[agent("implement"), agent("quota")], &[]).await;
    let claims = world.claim_all().await;
    world
        .commit(
            &claims["quota"],
            StepResult::Failed {
                class: FailureClass::QuotaExhausted,
                message: "quota".into(),
            },
        )
        .await;
    world.commit(&claims["implement"], over_budget()).await;
    world.resume().await;

    assert_eq!(
        world.run_state().await,
        ("blocked".into(), Some("step_rejected".into()))
    );
}

/// The `column:type:nullable` lines of a table, by column name.
async fn columns(world: &World, table: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT column_name || ':' || data_type || ':' || is_nullable FROM information_schema.columns WHERE table_schema='olympus' AND table_name=$1 ORDER BY column_name COLLATE \"C\"")
        .bind(table)
        .fetch_all(&world.db.admin)
        .await
        .expect("read the columns")
}

/// The keys of a table as `referenced:columns` for foreign keys and `unique:columns`.
async fn keys(world: &World, table: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT COALESCE(r.relname::text,'unique') || ':' || string_agg(a.attname::text, ',' ORDER BY k.ord) FROM pg_constraint c JOIN pg_class t ON t.oid=c.conrelid JOIN pg_namespace n ON n.oid=t.relnamespace LEFT JOIN pg_class r ON r.oid=c.confrelid CROSS JOIN LATERAL unnest(c.conkey) WITH ORDINALITY k(attnum,ord) JOIN pg_attribute a ON a.attrelid=t.oid AND a.attnum=k.attnum WHERE n.nspname='olympus' AND t.relname=$1 AND c.contype IN ('f','p','u') GROUP BY c.oid,r.relname")
        .bind(table)
        .fetch_all(&world.db.admin)
        .await
        .expect("read the keys")
}

fn typed(columns: &[(&str, &str)]) -> Vec<String> {
    let mut lines: Vec<String> = columns
        .iter()
        .map(|(name, kind)| match kind.strip_suffix('?') {
            Some(kind) => format!("{name}:{kind}:YES"),
            None => format!("{name}:{kind}:NO"),
        })
        .collect();
    lines.sort();
    lines
}

/// A table, whether it is append-only, its typed columns and keys it must have.
type Shape<'a> = (&'a str, bool, &'a [(&'a str, &'a str)], &'a [&'a str]);

#[tokio::test]
async fn rework_tables_have_the_card_shape() {
    const AT: &str = "timestamp with time zone";
    let world = World::start(&[agent("implement")], &[]).await;
    let tables: [Shape<'_>; 4] = [
        (
            "qa_check_review",
            true,
            &[
                ("id", "uuid"),
                ("project_id", "uuid"),
                ("run_id", "uuid"),
                ("verdict_id", "uuid"),
                ("reviewer_attempt_id", "uuid"),
                ("approved", "boolean"),
                ("rationale", "text"),
                ("recorded_at", AT),
            ],
            &[
                "unique:id",
                "unique:verdict_id",
                "unique:id,project_id",
                "run:run_id,project_id",
                "verification_verdict:verdict_id,project_id",
                "attempt:reviewer_attempt_id,project_id",
            ],
        ),
        (
            "rework_decision",
            true,
            &[
                ("id", "uuid"),
                ("project_id", "uuid"),
                ("run_id", "uuid"),
                ("gate_step_id", "uuid"),
                ("node_key", "text"),
                ("verdict_id", "uuid?"),
                ("category", "text?"),
                ("route", "text"),
                ("reason", "text"),
                ("review_id", "uuid?"),
                ("created_at", AT),
            ],
            &[
                "unique:id",
                "unique:gate_step_id",
                "run:run_id,project_id",
                "step:gate_step_id,project_id",
                "qa_check_review:review_id,project_id",
            ],
        ),
        (
            "finding_link",
            true,
            &[
                ("finding_id", "uuid"),
                ("project_id", "uuid"),
                ("run_id", "uuid"),
                ("linked_task_id", "uuid"),
                ("title", "text"),
                ("created_at", AT),
            ],
            &[
                "unique:finding_id",
                "unique:run_id,title",
                "finding:finding_id",
                "run:run_id,project_id",
                "task:linked_task_id,project_id",
            ],
        ),
        (
            "project_repository",
            false,
            &[
                ("project_id", "uuid"),
                ("repository", "text"),
                ("ci_workflow", "text"),
                ("updated_at", AT),
                ("auto_merge", "boolean"),
                ("agent_image", "text?"),
            ],
            &["unique:project_id", "project:project_id"],
        ),
    ];
    for (table, append_only, expected, expected_keys) in tables {
        assert_eq!(APPEND_ONLY_TABLES.contains(&table), append_only, "{table}");
        assert_eq!(MUTABLE_TABLES.contains(&table), !append_only, "{table}");
        assert_eq!(columns(&world, table).await, typed(expected), "{table}");
        let found = keys(&world, table).await;
        for key in expected_keys {
            assert!(found.iter().any(|k| k == key), "{table} {key}: {found:?}");
        }
        let guarded: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_trigger g JOIN pg_proc p ON p.oid=g.tgfoid WHERE g.tgrelid=to_regclass('olympus.' || $1) AND p.proname='forbid_mutation')")
            .bind(table)
            .fetch_one(&world.db.admin)
            .await
            .expect("read the triggers");
        assert_eq!(guarded, append_only, "{table}");
    }
}

/// The SQLSTATE of `statement` with `values` bound in order, rolled back either way.
async fn refusal(conn: &mut PgConnection, statement: &str, values: &[&str]) -> Option<String> {
    sqlx::query("BEGIN")
        .execute(&mut *conn)
        .await
        .expect("begin");
    let mut query = sqlx::query(statement);
    for value in values {
        query = query.bind(*value);
    }
    let code = query.execute(&mut *conn).await.err().map(|error| {
        let database = error.as_database_error().expect("a database error");
        database.code().expect("a code").into_owned()
    });
    sqlx::query("ROLLBACK")
        .execute(conn)
        .await
        .expect("roll back");
    code
}

#[tokio::test]
async fn rework_tables_check_their_values() {
    const CHECK: Option<&str> = Some("23514");
    let world = World::start(&[gate("check")], &[]).await;
    let claim = world.claim().await.expect("a ready step");
    let ProjectId(project) = claim.project_id;
    let mut conn = world.db.app.acquire().await.expect("a connection");

    let decision = format!(
        "INSERT INTO olympus.rework_decision (id,project_id,run_id,gate_step_id,node_key,category,route,reason,created_at) VALUES (gen_random_uuid(),'{project}','{}','{}','check',NULLIF($1,''),$2,$3,now())",
        world.run.0,
        claim.step_id.as_uuid()
    );
    let routes = [
        "pass",
        "developer",
        "qa",
        "ci_developer",
        "blocked_requirement",
        "blocked_ambiguous",
        "blocked_qa_review",
        "blocked_environment",
        "blocked_scope_change",
        "blocked_budget",
        "blocked_ci",
    ];
    for route in routes {
        let code = refusal(&mut conn, &decision, &["", route, "reason"]).await;
        assert_eq!(code, None, "{route}");
    }
    for category in ["implementation", "qa", "environment", "requirement"] {
        let code = refusal(&mut conn, &decision, &[category, "pass", "reason"]).await;
        assert_eq!(code, None, "{category}");
    }
    let longest = "r".repeat(500);
    let too_long = "r".repeat(501);
    assert_eq!(
        refusal(&mut conn, &decision, &["", "pass", &longest]).await,
        None
    );
    for values in [
        ["", "merge", "reason"],
        ["ambiguous", "pass", "reason"],
        ["", "pass", &too_long],
    ] {
        let code = refusal(&mut conn, &decision, &values).await;
        assert_eq!(code.as_deref(), CHECK, "{values:?}");
    }

    let repository = format!(
        "INSERT INTO olympus.project_repository (project_id,repository,ci_workflow,updated_at) VALUES ('{project}',$1,$2,now())"
    );
    for values in [
        ["acme/widgets", "candidate-build.yml"],
        ["a.b_c-1/d.e_f-2", "ci_1.yaml"],
    ] {
        let code = refusal(&mut conn, &repository, &values).await;
        assert_eq!(code, None, "{values:?}");
    }
    for values in [
        ["widgets", "ci.yml"],
        ["acme/widgets/extra", "ci.yml"],
        ["acme/wid gets", "ci.yml"],
        ["acme/widgets", "ci.txt"],
        ["acme/widgets", ".yml"],
        ["acme/widgets", "workflows/ci.yml"],
    ] {
        let code = refusal(&mut conn, &repository, &values).await;
        assert_eq!(code.as_deref(), CHECK, "{values:?}");
    }

    // A check is tested before the foreign keys, so unknown ids are enough here.
    let review = format!(
        "INSERT INTO olympus.qa_check_review (id,project_id,run_id,verdict_id,reviewer_attempt_id,approved,rationale,recorded_at) VALUES (gen_random_uuid(),'{project}','{}',gen_random_uuid(),gen_random_uuid(),true,$1,now())",
        world.run.0
    );
    for (length, expected) in [
        (9, CHECK),
        (10, Some("23503")),
        (1000, Some("23503")),
        (1001, CHECK),
    ] {
        let code = refusal(&mut conn, &review, &[&"r".repeat(length)]).await;
        assert_eq!(code.as_deref(), expected, "{length}");
    }
}
