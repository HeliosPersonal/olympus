//! Job results are untrusted, and how each end of a Job becomes a step result. Each case counts
//! the Jobs, because each Job is paid.

use olympus_app::{execution::Claim, worktrees::roles::HeadLimits};
use olympus_domain::workflow::{failure::FailureClass, roles::Role, step_result::StepResult};
use serde_json::{Value, json};
use sqlx::Row;

use crate::{
    cluster::{Act, BUNDLE_MEDIA, BUNDLE_NAME, End, RESULT_NAME, Upload, finding},
    support::{Delivery, Limits, Profile, QA_PATH, ROLES, Run, blocked, git},
};

/// The kinds of every finding of the run, sorted. The engine adds `step_rejected` to a rejected
/// step and `step_failed` to a step that failed for good.
async fn kinds(delivery: &Delivery, run: Run) -> Vec<String> {
    let mut kinds: Vec<String> = delivery
        .findings(run)
        .await
        .into_iter()
        .map(|found| found.kind)
        .collect();
    kinds.sort();
    kinds
}

fn sorted(kinds: &[&str]) -> Vec<String> {
    let mut kinds: Vec<String> = kinds.iter().map(|kind| (*kind).to_owned()).collect();
    kinds.sort();
    kinds
}

/// The step is blocked for `kind` after one Job and no head was recorded. `reported` are the
/// kinds of the agent findings that are kept.
async fn assert_blocked(
    delivery: &Delivery,
    run: Run,
    claim: &Claim,
    role: Role,
    kind: &str,
    reported: &[&str],
) {
    let outcome = delivery.step(claim).await;
    assert_eq!(outcome.result, blocked(kind), "{kind}");
    assert_eq!(delivery.jobs(run, role), 1, "{kind}");
    let mut all = vec![kind, "step_rejected"];
    all.extend_from_slice(reported);
    assert_eq!(kinds(delivery, run).await, sorted(&all), "{kind}");
    let agent: Vec<String> = delivery
        .agent_findings(run)
        .await
        .into_iter()
        .map(|found| found.kind)
        .collect();
    assert_eq!(agent, reported, "{kind}");
    let findings = delivery.findings(run).await;
    let blocker = findings.iter().find(|found| found.kind == kind);
    let blocker = blocker.expect("the blocker");
    assert_eq!(blocker.severity, "blocking", "{kind}");
    assert_eq!(blocker.attempt_id, Some(claim.attempt_id.as_uuid()));
    assert!(delivery.heads(run, role).await.is_empty(), "{kind}");
    delivery.assert_nothing_to_claim(run).await;
}

fn named<'a>(uploads: &'a mut [Upload], name: &str) -> &'a mut Upload {
    uploads
        .iter_mut()
        .find(|upload| upload.name.starts_with(name))
        .expect("the upload")
}

fn again(name: &'static str) -> Act {
    Act::uploads(move |uploads| {
        let copy = named(uploads, name).clone();
        uploads.push(copy);
    })
}

fn without(name: &'static str) -> Act {
    Act::uploads(move |uploads| uploads.retain(|upload| !upload.name.starts_with(name)))
}

fn typed(name: &'static str, media_type: &'static str) -> Act {
    Act::uploads(move |uploads| named(uploads, name).media_type = media_type.to_owned())
}

fn content(name: &'static str, bytes: Vec<u8>) -> Act {
    Act::uploads(move |uploads| named(uploads, name).bytes = bytes)
}

/// A bundle whose head has no history in common with the role branch.
fn orphan_bundle() -> Vec<u8> {
    let repo = tempfile::TempDir::new().expect("a repository");
    git(repo.path(), &["init", "--quiet"]);
    std::fs::write(repo.path().join("alone.txt"), "alone\n").expect("write a file");
    git(repo.path(), &["add", "--all"]);
    git(repo.path(), &["commit", "--quiet", "--message", "alone"]);
    git(
        repo.path(),
        &["bundle", "create", "--quiet", "out.bundle", "HEAD"],
    );
    std::fs::read(repo.path().join("out.bundle")).expect("read the bundle")
}

#[tokio::test]
async fn job_results_are_validated() {
    let delivery = Delivery::new().await;
    let large = json!({
        "schema_version": 1, "status": "succeeded", "summary": "Done.",
        "files": [], "findings": [], "data": "x".repeat(1 << 20)
    });
    let cases: Vec<(&str, Act)> = vec![
        ("second bundle", again(BUNDLE_NAME)),
        ("second result", again(RESULT_NAME)),
        ("second transcript", again("transcript-")),
        ("no result", without(RESULT_NAME)),
        ("no transcript", without("transcript-")),
        (
            "a name twice",
            Act::uploads(|uploads| {
                for text in ["one", "two"] {
                    uploads.push(Upload::new("notes.md", "text/markdown", text));
                }
            }),
        ),
        (
            "bundle type",
            typed(BUNDLE_NAME, "application/octet-stream"),
        ),
        ("result type", typed(RESULT_NAME, "application/json")),
        ("transcript type", typed("transcript-", "text/plain")),
        (
            "schema",
            content(RESULT_NAME, br#"{"schema_version":1}"#.to_vec()),
        ),
        (
            "oversize result",
            content(RESULT_NAME, large.to_string().into_bytes()),
        ),
        ("damaged bundle", Act::damaging(BUNDLE_NAME)),
        ("damaged result", Act::damaging(RESULT_NAME)),
        (
            "no bundle inside",
            content(BUNDLE_NAME, b"not a bundle".to_vec()),
        ),
        ("orphan head", content(BUNDLE_NAME, orphan_bundle())),
    ];
    for (name, act) in cases {
        let run = delivery.start_run().await;
        let (claim, _qa) = delivery.parallel(run).await;
        // The result also reports a finding. A result refused with the artifacts stores nothing;
        // one whose bundle the import refuses keeps what it reported.
        let reported: &[&str] = if matches!(name, "no bundle inside" | "orphan head") {
            &["note"]
        } else {
            &[]
        };
        delivery.cluster.script(Role::Developer, reporting(act));
        let outcome = delivery.step(&claim).await;
        assert_eq!(outcome.result, blocked("untrusted_result"), "{name}");
        assert_eq!(delivery.jobs(run, Role::Developer), 1, "{name}");
        assert!(
            delivery.heads(run, Role::Developer).await.is_empty(),
            "{name}"
        );
        let agent: Vec<String> = delivery
            .agent_findings(run)
            .await
            .into_iter()
            .map(|found| found.kind)
            .collect();
        assert_eq!(agent, reported, "{name}");
        assert_eq!(
            delivery.branch_tip(run, Role::Developer).await,
            delivery.world.main,
            "{name}"
        );
        let mut all = vec!["step_rejected", "untrusted_result"];
        all.extend_from_slice(reported);
        assert_eq!(kinds(&delivery, run).await, sorted(&all), "{name}");
        delivery.assert_nothing_to_claim(run).await;
    }

    // The developer touches a path of QA.
    let run = delivery.start_run().await;
    let (claim, _qa) = delivery.parallel(run).await;
    delivery.cluster.script(
        Role::Developer,
        Act::work(|work| {
            work.edits = vec![(QA_PATH.to_owned(), "#[test]\nfn weaker() {}\n".to_owned())];
            work.result["findings"] = json!([finding("note", "warning", "A note.", json!({}))]);
        }),
    );
    assert_blocked(
        &delivery,
        run,
        &claim,
        Role::Developer,
        "scope_violation",
        &["note"],
    )
    .await;
    assert_eq!(
        delivery.branch_tip(run, Role::Developer).await,
        delivery.world.main
    );

    // The agent says it failed. Its findings are kept, its work is not.
    let run = delivery.start_run().await;
    let (claim, _qa) = delivery.parallel(run).await;
    delivery.cluster.script(
        Role::Developer,
        Act::work(|work| {
            work.result["status"] = json!("failed");
            work.result["findings"] =
                json!([finding("cannot_do", "blocking", "No way.", json!({}))]);
        }),
    );
    assert_blocked(
        &delivery,
        run,
        &claim,
        Role::Developer,
        "agent_reported_failure",
        &["cannot_do"],
    )
    .await;

    // A role that changes nothing is tried again, and blocks at the last attempt.
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    for _ in 0..3 {
        delivery
            .cluster
            .script(Role::Developer, Act::work(|work| work.edits.clear()));
    }
    let mut current = claim;
    for attempt in 1..=2 {
        let outcome = delivery.step(&current).await;
        assert!(
            matches!(
                outcome.result,
                StepResult::Failed {
                    class: FailureClass::Transient,
                    ..
                }
            ),
            "attempt {attempt}: {:?}",
            outcome.result
        );
        assert!(delivery.findings(run).await.is_empty());
        current = delivery.claim(run).await;
        assert_eq!(current.node_key, "developer");
    }
    let outcome = delivery.step(&current).await;
    assert_eq!(outcome.result, blocked("missing_contribution"));
    assert_eq!(delivery.jobs(run, Role::Developer), 3);
    assert_eq!(
        kinds(&delivery, run).await,
        ["missing_contribution", "step_rejected"]
    );
    assert!(delivery.heads(run, Role::Developer).await.is_empty());
    let findings = delivery.findings(run).await;
    let blocker = findings
        .iter()
        .find(|found| found.kind == "missing_contribution")
        .expect("the blocker");
    assert_eq!(
        blocker.detail,
        json!({"role": "developer", "responsible": "developer"})
    );
    delivery.assert_nothing_to_claim(run).await;

    documents_are_validated(&delivery).await;
}

/// The act of a case with a finding added to the agent's result.
fn reporting(act: Act) -> Act {
    act.and_work(|work| {
        work.result["findings"] = json!([finding("note", "warning", "A note.", json!({}))]);
    })
}

/// The step, its role and the change that spoils its data.
type Case = (&'static str, Role, fn(&mut Value));

/// Explorer and analyst data that cannot be accepted fails for good: one Job, no document.
async fn documents_are_validated(delivery: &Delivery) {
    let cases: [Case; 6] = [
        ("context", Role::Explorer, |result| {
            result.as_object_mut().expect("a body").remove("data");
        }),
        ("context", Role::Explorer, |result| {
            result["data"]["files"][0]["why"] = json!("Crate\0 root.");
        }),
        ("context", Role::Explorer, |result| {
            result["data"]["source_revision"] = json!("a".repeat(40));
        }),
        ("analysis", Role::Analyst, |result| {
            result.as_object_mut().expect("a body").remove("data");
        }),
        ("analysis", Role::Analyst, |result| {
            result["data"]["criteria"][0]["text"] = json!("The feature\0 works as described here.");
        }),
        ("analysis", Role::Analyst, |result| {
            result["data"]["criteria"] = json!([]);
        }),
    ];
    for (index, (node, role, change)) in cases.into_iter().enumerate() {
        let run = delivery.start_run().await;
        let claim = delivery.claim_step(run, node).await;
        delivery
            .cluster
            .script(role, Act::work(move |work| change(&mut work.result)));
        let outcome = delivery.step(&claim).await;
        assert!(
            matches!(
                outcome.result,
                StepResult::Failed {
                    class: FailureClass::Permanent,
                    ..
                }
            ),
            "case {index}: {:?}",
            outcome.result
        );
        assert_eq!(delivery.jobs(run, role), 1, "case {index}");
        let table = if node == "context" {
            "olympus.context_pack"
        } else {
            "olympus.analyst_brief"
        };
        let documents: i64 =
            sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE run_id = $1"))
                .bind(run.id.as_uuid())
                .fetch_one(&delivery.world.db.admin)
                .await
                .expect("count documents");
        assert_eq!(documents, 0, "case {index}");
        // Data that reaches the submission is recorded there as rejected.
        let expected: &[&str] = match index {
            2 => &["context_pack_rejected", "step_failed"],
            5 => &["brief_rejected", "step_failed"],
            _ => &["step_failed"],
        };
        assert_eq!(kinds(delivery, run).await, expected, "case {index}");
        delivery.assert_nothing_to_claim(run).await;
    }

    // Only the developer and QA may bring a bundle.
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "context").await;
    delivery.cluster.script(
        Role::Explorer,
        Act::uploads(|uploads| {
            uploads.push(Upload::new(BUNDLE_NAME, BUNDLE_MEDIA, "a bundle"));
        }),
    );
    let outcome = delivery.step(&claim).await;
    assert_eq!(outcome.result, blocked("untrusted_result"));
    assert_eq!(delivery.jobs(run, Role::Explorer), 1);
    assert_eq!(
        kinds(delivery, run).await,
        ["step_rejected", "untrusted_result"]
    );
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn agent_text_never_fails_the_write() {
    const SECRET: &str = "sk-fixture-9f8e7d6c5b4a";
    let delivery = Delivery::new().await;
    delivery
        .world
        .registry
        .register(&"long-label-".repeat(8), SECRET);
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    delivery.cluster.script(
        Role::Developer,
        Act::work(|work| {
            // Redaction makes this summary longer than the column allows.
            let summary = format!("{SECRET}\0{}", "s".repeat(500 - SECRET.len() - 1));
            work.result["findings"] = json!([
                finding(
                    &format!("k\0{}", "k".repeat(100)),
                    "warning",
                    &summary,
                    json!({"ke\0y": ["va\0lue", SECRET]}),
                ),
                out_of_scope(&"t".repeat(300), "d".repeat(5000)),
                out_of_scope("", "An empty title is skipped.".to_owned()),
                out_of_scope("Nul\0 title", "Nul\0 description".to_owned()),
            ]);
            work.model = "claude\u{0}-sonnet".to_owned();
        }),
    );

    let outcome = delivery.step(&claim).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);
    assert_eq!(delivery.heads(run, Role::Developer).await.len(), 1);
    let findings = delivery.agent_findings(run).await;
    assert_eq!(findings.len(), 4, "{findings:?}");
    let first = findings
        .iter()
        .find(|found| found.kind.starts_with('k'))
        .expect("the first finding");
    assert_eq!(first.kind.chars().count(), 64);
    assert!(first.summary.chars().count() <= 500);
    let stored = serde_json::to_string(&(&first.summary, &first.detail)).expect("JSON");
    assert!(!stored.contains(SECRET), "{stored}");
    assert_eq!(first.detail["responsible"], "developer");
    assert!(
        first.detail["agent"].get("ke\u{fffd}y").is_some(),
        "{stored}"
    );

    let linked: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT l.title, t.brief->>'notes', t.lifecycle::text FROM olympus.finding_link l \
         JOIN olympus.task t ON t.id = l.linked_task_id WHERE l.run_id = $1 \
         ORDER BY l.title",
    )
    .bind(run.id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the links");
    assert_eq!(linked.len(), 2, "{linked:?}");
    assert_eq!(linked[0].0, "Nul\u{fffd} title");
    assert_eq!(linked[0].1, "Nul\u{fffd} description");
    assert_eq!(linked[1].0, "t".repeat(200));
    assert_eq!(linked[1].1, "d".repeat(4000));
    assert!(linked.iter().all(|link| link.2 == "draft"));
    let model: String = sqlx::query_scalar(
        "SELECT resolved_model FROM olympus.attempt_client_record WHERE attempt_id = $1",
    )
    .bind(claim.attempt_id.as_uuid())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the client record");
    assert_eq!(model, "claude\u{fffd}-sonnet");

    // At most five linked tasks of one result.
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    delivery.cluster.script(
        Role::Developer,
        Act::work(|work| {
            let many: Vec<Value> = (0..7)
                .map(|n| out_of_scope(&format!("Follow-up {n}"), "Later.".to_owned()))
                .collect();
            work.result["findings"] = json!(many);
        }),
    );
    let outcome = delivery.step(&claim).await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);
    let links: i64 =
        sqlx::query_scalar("SELECT count(*) FROM olympus.finding_link WHERE run_id = $1")
            .bind(run.id.as_uuid())
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("count links");
    assert_eq!(links, 5);
    assert_eq!(delivery.agent_findings(run).await.len(), 7);
}

fn out_of_scope(title: &str, description: String) -> Value {
    finding(
        "out_of_scope",
        "info",
        "Found on the way.",
        json!({"title": title, "description": description}),
    )
}

fn class_of(result: &StepResult) -> Option<FailureClass> {
    match result {
        StepResult::Failed { class, .. } => Some(*class),
        _ => None,
    }
}

/// The claim of `context` of a new run.
async fn context(delivery: &Delivery) -> (Run, Claim) {
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "context").await;
    (run, claim)
}

async fn client_records(delivery: &Delivery, claim: &Claim) -> Vec<(String, i32, String, String)> {
    sqlx::query(
        "SELECT client_version, turn_count, resolved_model, outcome \
         FROM olympus.attempt_client_record WHERE attempt_id = $1",
    )
    .bind(claim.attempt_id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the client records")
    .iter()
    .map(|row| {
        (
            row.get("client_version"),
            row.get("turn_count"),
            row.get("resolved_model"),
            row.get("outcome"),
        )
    })
    .collect()
}

/// The Claude Code version that both agent images install.
fn pinned_cli_version() -> String {
    let versions: Value =
        serde_json::from_str(include_str!("../../../../images/agent/cli-versions.json"))
            .expect("cli-versions.json");
    let version = versions["claude_code"]["version"].as_str();
    version.expect("a version").to_owned()
}

#[tokio::test]
async fn client_record_names_the_pinned_cli_version() {
    let delivery = Delivery::new().await;
    let (_run, claim) = context(&delivery).await;
    assert_eq!(delivery.step(&claim).await.result, StepResult::Succeeded);
    let records = client_records(&delivery, &claim).await;
    let versions: Vec<&str> = records.iter().map(|record| record.0.as_str()).collect();
    assert_eq!(versions, [pinned_cli_version()]);
}

/// Steps that are refused before any Job.
async fn assert_no_job(delivery: &Delivery, run: Run, claim: &Claim, kind: &str) {
    let outcome = delivery.step(claim).await;
    assert_eq!(outcome.result, blocked(kind));
    assert_eq!(delivery.all_jobs(run), 0, "{kind}");
    assert_eq!(
        kinds(delivery, run).await,
        sorted(&[kind, "step_rejected"]),
        "{kind}"
    );
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn job_failures_map() {
    let delivery = Delivery::new().await;

    delivery.revoke_grants().await;
    let (run, claim) = context(&delivery).await;
    assert_no_job(&delivery, run, &claim, "execution_grant_missing").await;

    delivery.grant(&[Role::Analyst]).await;
    let (run, claim) = context(&delivery).await;
    let outcome = delivery.step(&claim).await;
    assert_eq!(class_of(&outcome.result), Some(FailureClass::Permanent));
    assert_eq!(delivery.all_jobs(run), 0);
    assert_eq!(kinds(&delivery, run).await, ["step_failed"]);
    delivery.grant(&ROLES).await;

    for fault in [
        Profile::Missing(Role::Explorer),
        Profile::Of {
            asked: Role::Explorer,
            answered: Role::Qa,
        },
    ] {
        *delivery.faults.profile.lock().expect("fault") = Some(fault);
        let (run, claim) = context(&delivery).await;
        assert_no_job(&delivery, run, &claim, "profile_missing").await;
        *delivery.faults.profile.lock().expect("fault") = None;
    }

    let run = delivery.start_run().await;
    let (claim, _qa) = delivery.parallel(run).await;
    *delivery.faults.no_brief.lock().expect("fault") = true;
    let before = delivery.all_jobs(run);
    assert_eq!(
        delivery.step(&claim).await.result,
        blocked("inputs_unavailable")
    );
    assert_eq!(delivery.all_jobs(run), before);
    *delivery.faults.no_brief.lock().expect("fault") = false;

    let run = delivery.start_run().await;
    let (claim, _qa) = delivery.parallel(run).await;
    let limits = Limits {
        bundle_max_bytes: Some(1),
        ..Limits::default()
    };
    let outcome = delivery.handle_with(limits, &claim).await;
    assert_eq!(outcome.result, blocked("bundle_too_large"));
    assert_eq!(delivery.jobs(run, Role::Developer), 0);

    // No namespace quota: the step waits and keeps its attempts.
    let (run, claim) = context(&delivery).await;
    assert_eq!(delivery.step_row(&claim).await.attempts_left, 2);
    delivery
        .cluster
        .script(Role::Explorer, Act::ending(End::NoQuota));
    let outcome = delivery.step(&claim).await;
    assert_eq!(class_of(&outcome.result), Some(FailureClass::Transient));
    let row = delivery.step_row(&claim).await;
    assert_eq!((row.status.as_str(), row.attempts_left), ("ready", 3));
    assert_eq!(delivery.all_jobs(run), 0);
    assert!(kinds(&delivery, run).await.is_empty());
    let next = delivery.claim(run).await;
    assert_eq!(delivery.step(&next).await.result, StepResult::Succeeded);
    assert_eq!(delivery.all_jobs(run), 1);
    assert_eq!(
        client_records(&delivery, &next).await,
        [(
            pinned_cli_version(),
            2,
            "claude-sonnet-5".to_owned(),
            "succeeded".to_owned()
        )]
    );

    // The only account is busy: the same, and no Job.
    let (holder, holding) = context(&delivery).await;
    delivery
        .cluster
        .script(Role::Explorer, Act::ending(End::Hang));
    {
        let mut work = Box::pin(delivery.handle(&holding));
        tokio::select! {
            _ = &mut work => panic!("the hanging Job ended the step"),
            () = delivery.cluster.hanging() => {}
        }
    }
    assert_eq!(delivery.all_jobs(holder), 1);
    let (run, claim) = context(&delivery).await;
    assert_eq!(delivery.step_row(&claim).await.attempts_left, 2);
    let outcome = delivery.step(&claim).await;
    assert_eq!(class_of(&outcome.result), Some(FailureClass::Transient));
    let row = delivery.step_row(&claim).await;
    assert_eq!((row.status.as_str(), row.attempts_left), ("ready", 3));
    assert_eq!(delivery.all_jobs(run), 0);
    assert!(kinds(&delivery, run).await.is_empty());
    sqlx::query(
        "UPDATE olympus.agent_job SET state = 'finished', outcome = 'deleted', \
         finished_at = $1 WHERE state <> 'finished'",
    )
    .bind(delivery.world.now())
    .execute(&delivery.world.db.admin)
    .await
    .expect("free the account");

    // Each way a Job fails. Its uploads are not read.
    let failures = [
        (End::Evicted, FailureClass::Transient),
        (End::OutOfMemory, FailureClass::Permanent),
        (
            End::Exit {
                code: 1,
                message: None,
            },
            FailureClass::Transient,
        ),
        (
            End::Exit {
                code: 12,
                message: None,
            },
            FailureClass::Permanent,
        ),
    ];
    for (end, class) in failures {
        let label = format!("{end:?}");
        let run = delivery.start_run().await;
        let (claim, _qa) = delivery.parallel(run).await;
        delivery.cluster.script(Role::Developer, Act::ending(end));
        let outcome = delivery.step(&claim).await;
        assert_eq!(class_of(&outcome.result), Some(class), "{label}");
        assert_eq!(delivery.jobs(run, Role::Developer), 1, "{label}");
        assert!(
            delivery.heads(run, Role::Developer).await.is_empty(),
            "{label}"
        );
        assert!(
            client_records(&delivery, &claim).await.is_empty(),
            "{label}"
        );
        let expected: &[&str] = if class == FailureClass::Permanent {
            &["step_failed"]
        } else {
            &[]
        };
        assert_eq!(kinds(&delivery, run).await, expected, "{label}");
        if class == FailureClass::Transient {
            let next = delivery.claim(run).await;
            assert_eq!(next.node_key, "developer", "{label}");
            assert_eq!(delivery.step(&next).await.result, StepResult::Succeeded);
            assert_eq!(delivery.jobs(run, Role::Developer), 2, "{label}");
        } else {
            delivery.assert_nothing_to_claim(run).await;
        }
    }

    // Quota and login park the run; after one Job, no other one starts.
    let (run, claim) = context(&delivery).await;
    let reset = (delivery.world.now() + chrono::TimeDelta::hours(1)).to_rfc3339();
    delivery.cluster.script(
        Role::Explorer,
        Act::ending(End::Exit {
            code: 11,
            message: Some(json!({"reset_at": reset}).to_string()),
        }),
    );
    let outcome = delivery.step(&claim).await;
    assert_eq!(
        class_of(&outcome.result),
        Some(FailureClass::QuotaExhausted)
    );
    assert_eq!(delivery.all_jobs(run), 1);
    assert_eq!(delivery.run_state(run).await.0, "blocked");

    // The account stays unavailable until the reported reset: another run pays for no Job.
    let (parked, claim) = context(&delivery).await;
    let outcome = delivery.step(&claim).await;
    assert_eq!(
        class_of(&outcome.result),
        Some(FailureClass::QuotaExhausted)
    );
    assert_eq!(delivery.all_jobs(parked), 0);
    assert!(delivery.job_rows(parked, Role::Explorer).await.is_empty());
    assert_eq!(delivery.run_state(parked).await.0, "blocked");
    // Past the reset. No retry timer is fired, so both parked runs stay blocked and only the
    // runs below are claimed; the leases that end meanwhile are not reclaimed.
    delivery.world.advance(3601);
    assert_eq!(delivery.all_jobs(run), 1);

    let (run, claim) = context(&delivery).await;
    delivery.cluster.script(
        Role::Explorer,
        Act::ending(End::Exit {
            code: 10,
            message: None,
        }),
    );
    let outcome = delivery.step(&claim).await;
    assert_eq!(class_of(&outcome.result), Some(FailureClass::AuthExpired));
    assert_eq!(delivery.all_jobs(run), 1);
    // The account is marked, so the next run starts no Job at all.
    let (run, claim) = context(&delivery).await;
    let outcome = delivery.step(&claim).await;
    assert_eq!(class_of(&outcome.result), Some(FailureClass::AuthExpired));
    assert_eq!(delivery.all_jobs(run), 0);
}

/// The developer step of a new run ends blocked as untrusted and moves no head.
async fn assert_untrusted(delivery: &Delivery, limits: Limits, act: Act, label: &str) {
    let run = delivery.start_run().await;
    let (claim, _qa) = delivery.parallel(run).await;
    delivery.cluster.script(Role::Developer, act);
    let outcome = delivery.handle_with(limits, &claim).await;
    assert_eq!(outcome.result, blocked("untrusted_result"), "{label}");
    assert!(
        delivery.heads(run, Role::Developer).await.is_empty(),
        "{label}"
    );
    assert_eq!(
        delivery.branch_tip(run, Role::Developer).await,
        delivery.world.main,
        "{label}"
    );
}

/// The valid result bundle of a Job with a further commit that makes it longer than `bytes`.
fn grown_bundle(mirror: &std::path::Path, bundle: &mut Vec<u8>, bytes: usize) {
    let scratch = tempfile::TempDir::new().expect("a directory");
    let dir = scratch.path().join("repo");
    let mirror = mirror.to_str().expect("a UTF-8 path");
    git(scratch.path(), &["clone", "--quiet", mirror, "repo"]);
    std::fs::write(dir.join("in.bundle"), &*bundle).expect("write the bundle");
    let header = String::from_utf8_lossy(bundle);
    let base = header
        .lines()
        .find_map(|line| line.strip_prefix('-'))
        .map(|line| line[..40].to_owned())
        .expect("the bundle has a prerequisite");
    git(&dir, &["fetch", "--quiet", "in.bundle", "HEAD"]);
    git(&dir, &["checkout", "--quiet", "--detach", "FETCH_HEAD"]);
    std::fs::write(dir.join("src/big.bin"), vec![0_u8; bytes]).expect("a big file");
    git(&dir, &["add", "src/big.bin"]);
    git(
        &dir,
        &["-c", "core.compression=0", "commit", "--quiet", "-m", "big"],
    );
    git(
        &dir,
        &[
            "-c",
            "core.compression=0",
            "-c",
            "pack.compression=0",
            "bundle",
            "create",
            "--quiet",
            "out.bundle",
            "HEAD",
            &format!("^{base}"),
        ],
    );
    *bundle = std::fs::read(dir.join("out.bundle")).expect("read the bundle");
    assert!(bundle.len() > bytes, "the bundle is compressed");
}

#[tokio::test]
async fn oversized_result_bundle_blocks_without_import() {
    const LIMIT: usize = 200 * 1024 * 1024;
    let delivery = Delivery::new().await;
    let mirror = delivery
        .world
        .settings
        .repo_cache
        .join(format!("{}.git", delivery.world.slug));
    // Only the limit of the result read may refuse this bundle: the import accepts it.
    let limits = Limits {
        bundle_max_bytes: Some(1 << 30),
        head: Some(HeadLimits {
            max_inflated_bytes: 1 << 30,
            ..HeadLimits::default()
        }),
    };
    let act = Act::uploads(move |uploads| {
        grown_bundle(&mirror, &mut named(uploads, BUNDLE_NAME).bytes, LIMIT + 1);
    });
    assert_untrusted(&delivery, limits, act, "bundle above 200 MiB").await;
}

#[tokio::test]
async fn too_many_artifacts_block_the_step() {
    let delivery = Delivery::new().await;
    let act = Act::uploads(|uploads| {
        for n in uploads.len()..65 {
            uploads.push(Upload::new(&format!("note-{n}.md"), "text/markdown", "a"));
        }
    });
    assert_untrusted(&delivery, Limits::default(), act, "65 artifacts").await;
}

#[tokio::test]
async fn oversized_check_bundle_blocks_as_bundle_too_large() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "paired_verify").await;
    delivery.runner.too_large_next();

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_eq!(outcome.result, blocked("bundle_too_large"));
    assert_eq!(delivery.count_kind(run, "bundle_too_large").await, 1);
    assert_eq!(delivery.runner.runs(), 1);
    delivery.assert_nothing_to_claim(run).await;
}
