//! Acceptance tests of the pure rules of paired verification (AC-07, T7): which runner report
//! is accepted, what it decides, who owns the acceptance checks and when a verdict stops
//! counting. No database and no `git`.

use olympus_domain::{
    evidence::{
        CheckReport, CheckResult, ExitKind, GitFacts, InvalidationReason, MAX_RUNNER_TAIL_BYTES,
        MAX_SKIPPED, MAX_SKIPPED_CHARS, ReportError, STORED_TAIL_BYTES, StatusFacts, TreeEntry,
        VerdictOutcome, VerdictRow, VerdictStatus, check_qa_ownership, clean_text,
        composition_message, outcome, validate_report, verdict_status, verify_ref,
    },
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId, TaskId},
};
use uuid::Uuid;

#[path = "evidence_rules/job.rs"]
mod job;

fn result(command: &str, exit_kind: ExitKind, exit_code: Option<i32>) -> CheckResult {
    CheckResult {
        command: command.to_owned(),
        exit_kind,
        exit_code,
        duration_ms: 5,
        stdout_tail: String::new(),
        stderr_tail: String::new(),
        skipped_tests: Vec::new(),
    }
}

fn commands() -> Vec<String> {
    vec!["cargo test".to_owned(), "cargo clippy".to_owned()]
}

fn good() -> CheckReport {
    CheckReport {
        environment: "fixture-runner".to_owned(),
        results: vec![
            result("cargo test", ExitKind::Ok, Some(0)),
            result("cargo clippy", ExitKind::Ok, Some(0)),
        ],
    }
}

fn changed(change: impl FnOnce(&mut CheckReport)) -> Result<(), ReportError> {
    let mut report = good();
    change(&mut report);
    validate_report(&commands(), &report)
}

#[test]
fn report_rules() {
    assert_eq!(MAX_RUNNER_TAIL_BYTES, 65_536);
    assert_eq!(STORED_TAIL_BYTES, 4096);
    assert_eq!(MAX_SKIPPED, 1000);
    assert_eq!(MAX_SKIPPED_CHARS, 200);
    assert_eq!(validate_report(&commands(), &good()), Ok(()));

    assert_eq!(changed(|r| r.results.clear()), Err(ReportError::Empty));
    assert_eq!(
        changed(|r| {
            r.results.clear();
            r.environment.clear();
        }),
        Err(ReportError::Empty),
        "an empty report is the first failure"
    );
    assert_eq!(
        changed(|r| {
            r.results.pop();
        }),
        Err(ReportError::CommandMismatch)
    );
    assert_eq!(
        changed(|r| r.results.push(result("cargo test", ExitKind::Ok, Some(0)))),
        Err(ReportError::CommandMismatch)
    );
    assert_eq!(
        changed(|r| r.results.swap(0, 1)),
        Err(ReportError::CommandMismatch)
    );
    assert_eq!(
        changed(|r| {
            r.results[0].command = "cargo build".to_owned();
            r.environment.clear();
        }),
        Err(ReportError::CommandMismatch),
        "commands before the environment"
    );

    assert_eq!(
        changed(|r| r.environment.clear()),
        Err(ReportError::Environment)
    );
    assert_eq!(changed(|r| r.environment = "é".repeat(200)), Ok(()));
    assert_eq!(
        changed(|r| {
            r.environment = "e".repeat(201);
            r.results[0].exit_code = Some(1);
        }),
        Err(ReportError::Environment),
        "the environment before the exit code"
    );

    for (kind, code, accepted) in [
        (ExitKind::Ok, Some(0), true),
        (ExitKind::Ok, Some(1), false),
        (ExitKind::Ok, None, false),
        (ExitKind::TestFailed, Some(101), true),
        (ExitKind::TestFailed, None, true),
        (ExitKind::TestFailed, Some(0), false),
        (ExitKind::CompileError, Some(1), true),
        (ExitKind::CompileError, Some(0), false),
        (ExitKind::InfraError, Some(0), true),
        (ExitKind::Timeout, None, true),
        (ExitKind::MissingToolchain, Some(127), true),
    ] {
        let expected = if accepted {
            Ok(())
        } else {
            Err(ReportError::ExitCode)
        };
        assert_eq!(
            changed(|r| {
                r.results[1].exit_kind = kind;
                r.results[1].exit_code = code;
            }),
            expected,
            "{kind:?} {code:?}"
        );
    }

    let full = "x".repeat(MAX_RUNNER_TAIL_BYTES);
    let names = |count: usize, chars: usize| vec!["é".repeat(chars); count];
    assert_eq!(
        changed(|r| {
            r.results[0].stdout_tail = full.clone();
            r.results[0].stderr_tail = full.clone();
            r.results[0].skipped_tests = names(MAX_SKIPPED, MAX_SKIPPED_CHARS);
        }),
        Ok(())
    );
    let above = "x".repeat(MAX_RUNNER_TAIL_BYTES + 1);
    assert_eq!(
        changed(|r| r.results[0].stdout_tail = above.clone()),
        Err(ReportError::TooLarge)
    );
    assert_eq!(
        changed(|r| r.results[1].stderr_tail = above.clone()),
        Err(ReportError::TooLarge)
    );
    assert_eq!(
        changed(|r| r.results[0].skipped_tests = names(MAX_SKIPPED + 1, 1)),
        Err(ReportError::TooLarge)
    );
    assert_eq!(
        changed(|r| r.results[0].skipped_tests = names(1, MAX_SKIPPED_CHARS + 1)),
        Err(ReportError::TooLarge)
    );
    assert_eq!(
        changed(|r| {
            r.results[0].exit_code = Some(1);
            r.results[0].stdout_tail = above.clone();
        }),
        Err(ReportError::ExitCode),
        "the exit code before the size"
    );

    assert_eq!(clean_text("abcdef", 3), "def");
    assert_eq!(clean_text("abc", 4096), "abc");
    assert_eq!(clean_text("a\0b", 4096), "a\u{FFFD}b");
    // NUL is replaced before the cut, so the three bytes of the mark count.
    assert_eq!(clean_text("ab\0", 3), "\u{FFFD}");
    assert_eq!(clean_text("éa", 2), "a");
    assert_eq!(clean_text("aé", 1), "");
}

#[test]
fn outcome_table() {
    let of = |kinds: &[ExitKind]| {
        let results: Vec<CheckResult> = kinds
            .iter()
            .map(|kind| result("check", *kind, None))
            .collect();
        outcome(&results)
    };
    use ExitKind::{CompileError, InfraError, MissingToolchain, Ok, TestFailed, Timeout};
    assert_eq!(of(&[Ok, Ok]), VerdictOutcome::Pass);
    assert_eq!(of(&[Ok, TestFailed]), VerdictOutcome::Fail);
    assert_eq!(of(&[CompileError, Ok]), VerdictOutcome::Fail);
    for environment in [InfraError, Timeout, MissingToolchain] {
        assert_eq!(of(&[Ok, environment]), VerdictOutcome::Environment);
        assert_eq!(of(&[TestFailed, environment]), VerdictOutcome::Environment);
        assert_eq!(
            of(&[environment, CompileError]),
            VerdictOutcome::Environment
        );
    }
    assert_eq!(VerdictOutcome::Pass.as_str(), "pass");
    assert_eq!(VerdictOutcome::Fail.as_str(), "fail");
    assert_eq!(VerdictOutcome::Environment.as_str(), "environment");
}

fn entry(path: &str, mode: &str, object: char) -> TreeEntry {
    TreeEntry {
        path: path.to_owned(),
        mode: mode.to_owned(),
        object_id: object.to_string().repeat(40),
    }
}

#[test]
fn qa_ownership_table() {
    let a = entry("tests/acceptance/a.rs", "100644", 'a');
    let b = entry("tests/acceptance/b.rs", "100644", 'b');
    let paths = |names: &[&str]| -> Result<(), Vec<String>> {
        Err(names.iter().map(|name| (*name).to_owned()).collect())
    };
    let qa = [a.clone(), b.clone()];
    assert_eq!(check_qa_ownership(&qa, &qa), Ok(()));
    assert_eq!(check_qa_ownership(&[], &[]), Ok(()));
    assert_eq!(
        check_qa_ownership(&qa, std::slice::from_ref(&a)),
        paths(&["tests/acceptance/b.rs"]),
        "missing from the composed tree"
    );
    assert_eq!(
        check_qa_ownership(std::slice::from_ref(&b), &qa),
        paths(&["tests/acceptance/a.rs"]),
        "added to the composed tree"
    );
    let content = entry("tests/acceptance/a.rs", "100644", 'c');
    assert_eq!(
        check_qa_ownership(&qa, &[content, b.clone()]),
        paths(&["tests/acceptance/a.rs"])
    );
    let mode = entry("tests/acceptance/b.rs", "100755", 'b');
    assert_eq!(
        check_qa_ownership(&qa, &[a.clone(), mode]),
        paths(&["tests/acceptance/b.rs"])
    );
    // Every path once, sorted, whichever side differs.
    let added = entry("tests/acceptance/0.rs", "100644", 'd');
    assert_eq!(
        check_qa_ownership(&[b.clone(), a], &[entry(&b.path, "120000", 'e'), added]),
        paths(&[
            "tests/acceptance/0.rs",
            "tests/acceptance/a.rs",
            "tests/acceptance/b.rs"
        ])
    );

    let run = RunId(Uuid::from_u128(7));
    let (developer, qa_sha) = ("d".repeat(40), "e".repeat(40));
    assert_eq!(
        composition_message(run, 3, &developer, &qa_sha),
        format!(
            "Olympus composition\n\nrun: {run}\nbrief: 3\ndeveloper: {developer}\nqa: {qa_sha}\n"
        )
    );
    assert_eq!(
        verify_ref(run, &developer),
        format!("refs/olympus/verify/{run}/{developer}")
    );
}

const COMPOSED: &str = "1111111111111111111111111111111111111111";
const TREE: &str = "2222222222222222222222222222222222222222";
const DEVELOPER: &str = "3333333333333333333333333333333333333333";
const QA: &str = "4444444444444444444444444444444444444444";
const OTHER: &str = "5555555555555555555555555555555555555555";

fn verdict() -> VerdictRow {
    VerdictRow {
        id: Uuid::from_u128(1),
        project_id: ProjectId(Uuid::from_u128(2)),
        run_id: RunId(Uuid::from_u128(3)),
        task_id: TaskId(Uuid::from_u128(4)),
        step_id: StepId(Uuid::from_u128(5)),
        attempt_id: AttemptId(Uuid::from_u128(6)),
        analyst_brief_id: Uuid::from_u128(7),
        brief_revision: 1,
        base_sha: "0".repeat(40),
        developer_sha: DEVELOPER.to_owned(),
        qa_sha: QA.to_owned(),
        parent_composed_sha: None,
        composed_commit_sha: COMPOSED.to_owned(),
        composed_tree_sha: TREE.to_owned(),
        outcome: VerdictOutcome::Pass,
        runner_environment: "fixture-runner".to_owned(),
        checks: Vec::new(),
        qa_check_manifest: Vec::new(),
        evidence_artifact_id: ArtifactId(Uuid::from_u128(8)),
    }
}

fn facts() -> StatusFacts {
    StatusFacts {
        brief_id: Uuid::from_u128(7),
        brief_revision: 1,
        developer_head: DEVELOPER.to_owned(),
        qa_head: QA.to_owned(),
        git: Some(GitFacts {
            recomputed_tree: Some(TREE.to_owned()),
            pinned: Some((COMPOSED.to_owned(), TREE.to_owned())),
        }),
    }
}

fn status(change: impl FnOnce(&mut StatusFacts)) -> VerdictStatus {
    let mut facts = facts();
    change(&mut facts);
    verdict_status(&verdict(), &facts)
}

fn git_facts(facts: &mut StatusFacts) -> &mut GitFacts {
    facts.git.as_mut().expect("git facts")
}

#[test]
fn status_table() {
    use InvalidationReason::{
        CriteriaSuperseded, DeveloperShaChanged, QaShaChanged, RefMoved, TreeChanged,
    };
    let invalid = |reasons: Vec<InvalidationReason>| VerdictStatus::Invalidated(reasons);
    let other = || OTHER.to_owned();

    assert_eq!(status(|_| {}), VerdictStatus::Current);
    assert_eq!(status(|f| f.git = None), VerdictStatus::Current);
    assert_eq!(
        status(|f| {
            f.brief_id = Uuid::from_u128(9);
            f.brief_revision = 2;
        }),
        invalid(vec![CriteriaSuperseded {
            current_revision: 2
        }])
    );
    assert_eq!(
        status(|f| f.developer_head = other()),
        invalid(vec![DeveloperShaChanged { current: other() }])
    );
    assert_eq!(
        status(|f| f.qa_head = other()),
        invalid(vec![QaShaChanged { current: other() }])
    );
    assert_eq!(
        status(|f| git_facts(f).recomputed_tree = Some(other())),
        invalid(vec![TreeChanged {
            recomputed: Some(other())
        }])
    );
    assert_eq!(
        status(|f| git_facts(f).recomputed_tree = None),
        invalid(vec![TreeChanged { recomputed: None }])
    );
    assert_eq!(
        status(|f| git_facts(f).pinned = None),
        invalid(vec![RefMoved { found: None }])
    );
    assert_eq!(
        status(|f| git_facts(f).pinned = Some((other(), TREE.to_owned()))),
        invalid(vec![RefMoved {
            found: Some(other())
        }])
    );
    assert_eq!(
        status(|f| git_facts(f).pinned = Some((COMPOSED.to_owned(), other()))),
        invalid(vec![RefMoved {
            found: Some(COMPOSED.to_owned())
        }])
    );
    // Two at once, and database facts alone.
    assert_eq!(
        status(|f| {
            f.qa_head = other();
            f.developer_head = other();
            f.git = None;
        }),
        invalid(vec![
            DeveloperShaChanged { current: other() },
            QaShaChanged { current: other() }
        ])
    );
    assert_eq!(
        status(|f| {
            f.brief_id = Uuid::from_u128(9);
            f.brief_revision = 2;
            f.developer_head = other();
            f.qa_head = other();
            let git = git_facts(f);
            git.recomputed_tree = None;
            git.pinned = None;
        }),
        invalid(vec![
            CriteriaSuperseded {
                current_revision: 2
            },
            DeveloperShaChanged { current: other() },
            QaShaChanged { current: other() },
            TreeChanged { recomputed: None },
            RefMoved { found: None },
        ])
    );
}
