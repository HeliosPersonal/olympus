//! constant-learning-poc T4, AC-04: the pure rules of release candidate evidence.

use chrono::{DateTime, Duration, Utc};
use olympus_domain::release::{
    CandidateFacts, EVIDENCE_MAX_AGE_SECS, EvidenceKind, EvidenceRow, EvidenceStatus, Reason,
    ResultError, evaluate, result_status, verification_revision,
};
use serde_json::{Value, json};

const REPO: &str = "ghcr.io/heliospersonal/constant-learning";

fn hex64(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("timestamp")
}

fn smoke() -> Value {
    json!({"status":"passed","fixture_id":"smoke-0123456789","image_digest_run":hex64('1'),
        "health_status":200,"cleanup":"removed",
        "started_at":"2026-12-25T10:00:00Z","finished_at":"2026-12-25T10:01:00Z"})
}

fn tests_result(passed: i64, failed: i64) -> Value {
    json!({"suite":"dotnet-test","passed":passed,"failed":failed,"skipped":0})
}

fn pair() -> Value {
    json!({"implementation_commit_sha":"c".repeat(40),"qa_commit_sha":"d".repeat(40),
        "verdict_id":"00000000-0000-7000-8000-000000000001"})
}

fn status(kind: EvidenceKind, result: &Value) -> Result<EvidenceStatus, ResultError> {
    result_status(kind, result, REPO, &hex64('1'))
}

fn row(kind: EvidenceKind, attempt: i32, result: Value) -> EvidenceRow {
    EvidenceRow {
        kind,
        status: EvidenceStatus::Passed,
        producer_run_id: "42".into(),
        producer_run_attempt: attempt,
        observed_at: at("2026-12-25T10:00:00Z"),
        result,
    }
}

fn all_rows() -> Vec<EvidenceRow> {
    vec![
        row(EvidenceKind::Build, 1, json!({"image":REPO})),
        row(EvidenceKind::Tests, 1, tests_result(3, 0)),
        row(EvidenceKind::Smoke, 1, smoke()),
        row(EvidenceKind::Pair, 0, pair()),
    ]
}

fn facts() -> CandidateFacts {
    CandidateFacts {
        superseded: false,
        target_revision: None,
        base_digest: None,
    }
}

#[test]
fn verification_revision_matches_golden_value() {
    let golden = "a5977b368857e99660c45cde704e128a6036c7a46639499868dd7905346ff0cf";
    let mut rows = all_rows();
    assert_eq!(verification_revision(&rows).as_deref(), Some(golden));
    // Only the newest row of each kind counts, in the fixed kind order.
    rows.reverse();
    let mut older = row(EvidenceKind::Tests, 9, tests_result(0, 1));
    older.status = EvidenceStatus::Failed;
    rows.insert(0, older);
    assert_eq!(verification_revision(&rows).as_deref(), Some(golden));
    for missing in 0..4 {
        let mut partial = all_rows();
        partial.remove(missing);
        assert_eq!(verification_revision(&partial), None);
    }
}

#[test]
fn simulated_or_estimated_result_is_refused() {
    for key in ["simulated", "estimated"] {
        for (kind, mut result) in [
            (EvidenceKind::Build, json!({"image":REPO})),
            (EvidenceKind::Tests, tests_result(3, 0)),
            (EvidenceKind::Smoke, smoke()),
            (EvidenceKind::Pair, pair()),
        ] {
            result[key] = json!(true);
            assert_eq!(
                status(kind, &result),
                Err(ResultError::Simulated),
                "{kind:?} {key}"
            );
        }
        let nested = json!({"image":{"inner":[{key:true}]}});
        assert_eq!(
            status(EvidenceKind::Build, &nested),
            Err(ResultError::Simulated)
        );
    }
}

#[test]
fn result_status_table() {
    use EvidenceKind::{Build, Pair, Smoke, Tests};
    let passed = Ok(EvidenceStatus::Passed);
    let failed = Ok(EvidenceStatus::Failed);
    let invalid = Err(ResultError::Invalid);

    assert_eq!(status(Build, &json!({"image":REPO})), passed);
    assert_eq!(
        status(Build, &json!({"image":"ghcr.io/other/image"})),
        invalid
    );
    assert_eq!(status(Build, &json!({"image":REPO,"extra":1})), invalid);
    assert_eq!(status(Build, &json!({})), invalid);

    assert_eq!(status(Tests, &tests_result(1, 0)), passed);
    assert_eq!(status(Tests, &tests_result(3, 1)), failed);
    assert_eq!(status(Tests, &tests_result(0, 0)), failed);
    assert_eq!(status(Tests, &tests_result(-1, 0)), invalid);
    for (key, value) in [
        ("suite", json!("jest")),
        ("passed", json!("3")),
        ("skipped", json!(1.5)),
        ("extra", json!(1)),
    ] {
        let mut result = tests_result(3, 0);
        result[key] = value;
        assert_eq!(status(Tests, &result), invalid, "tests {key}");
    }

    assert_eq!(status(Smoke, &smoke()), passed);
    for (key, value) in [
        ("status", json!("failed")),
        ("status", json!("timeout")),
        ("cleanup", json!("failed")),
        ("health_status", json!(503)),
        ("image_digest_run", json!(hex64('2'))),
    ] {
        let mut result = smoke();
        result[key] = value;
        assert_eq!(status(Smoke, &result), failed, "smoke {key}");
    }
    for (key, value) in [
        ("status", json!("skipped")),
        ("cleanup", json!("kept")),
        ("fixture_id", json!("")),
        ("image_digest_run", json!("sha256:11")),
        ("health_status", json!(-1)),
        ("started_at", json!("yesterday")),
        ("finished_at", json!(null)),
        ("extra", json!(1)),
    ] {
        let mut result = smoke();
        result[key] = value;
        assert_eq!(status(Smoke, &result), invalid, "smoke {key}");
    }
    let mut short = smoke();
    short.as_object_mut().expect("object").remove("cleanup");
    assert_eq!(status(Smoke, &short), invalid);

    assert_eq!(status(Pair, &pair()), passed);
    for (key, value) in [
        ("implementation_commit_sha", json!("C".repeat(40))),
        ("qa_commit_sha", json!("d")),
        ("verdict_id", json!("not-a-uuid")),
        ("extra", json!(1)),
    ] {
        let mut result = pair();
        result[key] = value;
        assert_eq!(status(Pair, &result), invalid, "pair {key}");
    }
}

#[test]
fn evaluate_reports_reasons_in_order() {
    let now = at("2026-12-25T10:00:00Z");

    let complete = evaluate(&facts(), &all_rows(), now);
    assert!(complete.qualified);
    assert_eq!(complete.reasons, Vec::<Reason>::new());

    let none = evaluate(&facts(), &[], now);
    assert!(!none.qualified);
    assert_eq!(
        none.reasons,
        [
            Reason::MissingBuild,
            Reason::MissingTests,
            Reason::MissingSmoke,
            Reason::MissingPair
        ]
    );

    let mut rows = all_rows();
    for index in [1, 2] {
        rows[index].status = EvidenceStatus::Failed;
        rows[index].producer_run_id = "99".into();
    }
    let changed = CandidateFacts {
        superseded: true,
        target_revision: None,
        base_digest: Some(hex64('2')),
    };
    let later = now + Duration::seconds(EVIDENCE_MAX_AGE_SECS + 1);
    let verdict = evaluate(&changed, &rows, later);
    assert!(!verdict.qualified);
    assert_eq!(
        verdict.reasons,
        [
            Reason::TestsFailed,
            Reason::SmokeFailed,
            Reason::ProducerRunMismatch,
            Reason::StaleEvidence,
            Reason::TargetChanged,
            Reason::Superseded
        ]
    );

    // Exactly the maximum age still passes.
    let limit = now + Duration::seconds(EVIDENCE_MAX_AGE_SECS);
    assert!(evaluate(&facts(), &all_rows(), limit).qualified);

    // The last row of a kind counts.
    let mut retried = all_rows();
    let mut failed = row(EvidenceKind::Tests, 2, tests_result(0, 1));
    failed.status = EvidenceStatus::Failed;
    retried.push(failed);
    assert_eq!(
        evaluate(&facts(), &retried, now).reasons,
        [Reason::TestsFailed]
    );
    retried.push(row(EvidenceKind::Tests, 3, tests_result(3, 0)));
    assert!(evaluate(&facts(), &retried, now).qualified);
}

fn contract(path: &str) -> Value {
    let full = format!(
        "{}/../../contracts/release/{path}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("read {full}: {e}"));
    serde_json::from_str(&text).expect("contract file is JSON")
}

#[test]
fn producer_fixtures_match_request_schema() {
    let validator = jsonschema::validator_for(&contract("evidence.schema.json")).expect("schema");
    for kind in ["build", "tests", "smoke"] {
        let body = contract(&format!("fixtures/{kind}-body.json"));
        assert_eq!(body["kind"], kind);
        assert!(validator.is_valid(&body), "{kind} fixture must pass");
        let mut extra = body.clone();
        extra["producer_repository"] = json!("HeliosPersonal/constant-learning");
        assert!(!validator.is_valid(&extra), "{kind} with an extra key");
        let mut pair = body.clone();
        pair["kind"] = json!("pair");
        assert!(!validator.is_valid(&pair), "pair is not accepted");
        for key in body.as_object().expect("object").keys() {
            let mut short = body.clone();
            short.as_object_mut().expect("object").remove(key);
            assert!(!validator.is_valid(&short), "{kind} without {key}");
        }
    }
}
