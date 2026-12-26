//! Acceptance tests of `olympus-runner checks` and `report` (AC-13, agent-delivery T13): the
//! built binary on a throwaway repository. The check commands are shell commands that write TRX
//! files, so no .NET, cluster or API is needed.

// reason: test code spawns the binary and reads the environment
#![allow(clippy::disallowed_methods)]

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

use olympus_domain::evidence::{CheckReport, CheckResult, ExitKind};
use olympus_testkit::{git::temp_git_repo, new_id};
use serde_json::json;
use tempfile::TempDir;

#[path = "job_checks/upload.rs"]
mod upload;

const QA_PATH: &str = "Tests/Acceptance/";
const QA_FILE: &str = "Tests/Acceptance/GreetingTests.cs";
const QA_SOURCE: &str = "namespace App;\n\npublic class GreetingTests\n{\n    [Fact]\n    public void Greets() { }\n}\n";
const DEADLINE: Duration = Duration::from_secs(60);

/// Waits for the process and kills it after the deadline.
fn finish(mut child: Child) -> Output {
    let end = Instant::now() + DEADLINE;
    while child.try_wait().expect("poll the runner").is_none() {
        if Instant::now() >= end {
            child.kill().expect("kill the runner");
            panic!("olympus-runner did not end in {DEADLINE:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("the output")
}

fn command(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_olympus-runner"));
    command
        .args(args)
        .env("CI", "true")
        .env("OLYMPUS_HOST_ONLY", "leak")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("run git");
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A work directory with `input.bundle`, and the spec of its commit.
struct Job {
    dir: TempDir,
    commit: String,
    tree: String,
}

impl Job {
    fn new(files: &[(&str, &str)]) -> Self {
        let source = TempDir::new().expect("source");
        for (path, content) in files {
            let target = source.path().join(path);
            std::fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
            std::fs::write(target, content).expect("write a file");
        }
        let (repo, commit) = temp_git_repo(source.path());
        let root = repo.path.parent().expect("a work tree").to_path_buf();
        let tree = git(&root, &["rev-parse", "HEAD^{tree}"]);
        let dir = TempDir::new().expect("work directory");
        let bundle = dir.path().join("input.bundle");
        let bundle = bundle.to_str().expect("utf-8 path").to_owned();
        git(&root, &["bundle", "create", "--quiet", &bundle, "HEAD"]);
        Self { dir, commit, tree }
    }

    fn workdir(&self) -> &str {
        self.dir.path().to_str().expect("utf-8 path")
    }

    fn envelope(&self, commands: &[&str], tree: &str, timeout: u64) -> String {
        let id = new_id();
        let spec = json!({
            "project_id": id, "run_id": id, "step_id": id, "attempt_id": id,
            "bundle": {"artifact_id": id, "name": "input.bundle"},
            "commit_sha": self.commit,
            "tree_sha": tree,
            "commands": commands,
            "qa_paths": [QA_PATH],
            "command_timeout_seconds": timeout,
            "deadline_seconds": 1800,
        });
        let path = self.dir.path().join("envelope.json");
        std::fs::write(&path, spec.to_string()).expect("write the envelope");
        path.to_str().expect("utf-8 path").to_owned()
    }

    fn checks(&self, commands: &[&str], tree: &str, timeout: u64) -> Output {
        let envelope = self.envelope(commands, tree, timeout);
        let args = [
            "checks",
            "--envelope",
            &envelope,
            "--workdir",
            self.workdir(),
        ];
        finish(command(&args).spawn().expect("start the runner"))
    }

    fn report_path(&self) -> PathBuf {
        self.dir.path().join("report/check-report.json")
    }

    /// Runs the commands and returns the written report.
    fn report(&self, commands: &[&str], timeout: u64) -> CheckReport {
        let output = self.checks(commands, &self.tree, timeout);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let bytes = std::fs::read(self.report_path()).expect("the report");
        let report: CheckReport = serde_json::from_slice(&bytes).expect("a report");
        let named: Vec<&str> = report.results.iter().map(|r| r.command.as_str()).collect();
        assert_eq!(named, commands);
        report
    }
}

/// A shell command that writes a TRX file with one result per `(class, method, outcome)`.
fn trx(file: &str, results: &[(&str, &str, &str)]) -> String {
    let mut run = "<TestRun><Results>".to_owned();
    let mut definitions = "<TestDefinitions>".to_owned();
    for (index, (class, method, outcome)) in results.iter().enumerate() {
        run.push_str(&format!(
            r#"<UnitTestResult testId="{index}" testName="{class}.{method}" outcome="{outcome}" />"#
        ));
        definitions.push_str(&format!(
            r#"<UnitTest id="{index}"><TestMethod className="{class}" name="{method}" /></UnitTest>"#
        ));
    }
    format!(
        "printf '%s' '{run}</Results>{definitions}</TestDefinitions></TestRun>' \
         > \"$VSTestResultsDirectory/{file}.trx\""
    )
}

fn greets(outcome: &str) -> String {
    trx("a", &[("App.GreetingTests", "Greets", outcome)])
}

fn kinds(report: &CheckReport) -> Vec<(ExitKind, Option<i32>)> {
    let pair = |result: &CheckResult| (result.exit_kind, result.exit_code);
    report.results.iter().map(pair).collect()
}

fn qa_job() -> Job {
    Job::new(&[(QA_FILE, QA_SOURCE)])
}

#[test]
fn passing_commands_pass() {
    let ran = greets("Passed");
    // Never `CI`, never a variable of the host; TRX is switched on.
    let environment = "test -z \"$CI\" && test -z \"$OLYMPUS_HOST_ONLY\" \
                       && test \"$VSTestLogger\" = trx && test -f Tests/Acceptance/GreetingTests.cs";
    let job = qa_job();
    let report = job.report(&[&ran, environment], 30);
    let ok = (ExitKind::Ok, Some(0));
    assert_eq!(kinds(&report), [ok, ok], "{report:?}");
}

#[test]
fn failing_command_fails() {
    let ran = greets("Passed");
    let report = qa_job().report(&["exit 3", "echo 'error CS1002' >&2; exit 1", &ran], 30);
    assert_eq!(
        kinds(&report),
        [
            (ExitKind::TestFailed, Some(3)),
            (ExitKind::CompileError, Some(1)),
            (ExitKind::Ok, Some(0)),
        ],
        "every command runs, also after a failure"
    );
}

#[test]
fn slow_command_times_out() {
    let job = qa_job();
    let marker = job.dir.path().join("late");
    let slow = format!("(sleep 3; touch '{}') & wait", marker.display());
    let started = Instant::now();
    let report = job.report(&[&slow], 1);
    assert_eq!(report.results[0].exit_kind, ExitKind::Timeout);
    // The whole process group is gone: nothing writes the marker afterwards.
    while started.elapsed() < Duration::from_secs(5) {
        assert!(!marker.exists(), "a child outlived the time limit");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn missing_toolchain_is_environment() {
    let report = qa_job().report(&["olympus-no-such-tool build"], 30);
    assert_eq!(kinds(&report), [(ExitKind::MissingToolchain, Some(127))]);
}

#[test]
fn tree_mismatch_is_refused() {
    let job = qa_job();
    let output = job.checks(&["touch ran"], &"0".repeat(40), 30);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!job.report_path().exists());
    assert!(!job.dir.path().join("repo/ran").exists(), "no command ran");
}

/// The last result of a run whose commands all succeeded without the acceptance test.
fn gap(job: &Job, commands: &[&str]) -> CheckResult {
    let report = job.report(commands, 30);
    let (last, before) = report.results.split_last().expect("results");
    assert!(before.iter().all(|r| r.exit_kind == ExitKind::Ok));
    assert_eq!(
        (last.exit_kind, last.exit_code),
        (ExitKind::TestFailed, None),
        "{last:?}"
    );
    last.clone()
}

#[test]
fn skipped_acceptance_test_is_not_a_pass() {
    let skipped = greets("NotExecuted");
    // Deleting the source after the start changes nothing about what is required.
    let remove = format!("rm {QA_FILE}");
    let last = gap(&qa_job(), &[&remove, &skipped]);
    assert!(
        last.stderr_tail.contains("GreetingTests.Greets"),
        "{last:?}"
    );
}

#[test]
fn missing_acceptance_test_is_not_a_pass() {
    let other = trx("a", &[("App.OtherTests", "Greets", "Passed")]);
    let last = gap(&qa_job(), &[&other]);
    assert!(
        last.stderr_tail.contains("GreetingTests.Greets"),
        "{last:?}"
    );
}

#[test]
fn no_acceptance_test_is_not_a_pass() {
    let ran = greets("Passed");
    let job = Job::new(&[("Tests/Unit/GreetingTests.cs", QA_SOURCE)]);
    let last = gap(&job, &[&ran]);
    assert!(
        last.stderr_tail
            .contains("no acceptance test in the QA paths"),
        "{last:?}"
    );
}

#[test]
fn executed_acceptance_tests_pass() {
    let other = trx("b", &[("App.UnitTests", "Stores", "NotExecuted")]);
    // Each command has its own results directory, and every TRX file of it counts.
    let both = format!("{} && {other}", greets("Passed"));
    let report = qa_job().report(&[&both, "true"], 30);
    let ok = (ExitKind::Ok, Some(0));
    assert_eq!(kinds(&report), [ok, ok], "{report:?}");
}

#[test]
fn skipped_tests_are_named_from_trx() {
    let long = "x".repeat(300);
    let first = trx(
        "b",
        &[
            ("App.Zed", "Last", "NotExecuted"),
            ("App.GreetingTests", "Greets", "Passed"),
        ],
    );
    let second = trx("c", &[("App.Alpha", "First", "NotExecuted")]);
    let both = format!("{first} && {second}");
    let cut = trx("d", &[("App", &long, "NotExecuted")]);
    let report = qa_job().report(&[&both, &cut, "true"], 30);
    assert_eq!(
        report.results[0].skipped_tests,
        ["App.Alpha.First", "App.Zed.Last"]
    );
    let name: String = format!("App.{long}").chars().take(200).collect();
    assert_eq!(report.results[1].skipped_tests, [name]);
    assert!(report.results[2].skipped_tests.is_empty());
}

#[test]
fn skipped_tests_over_the_limit_are_counted() {
    let names: Vec<String> = (0..1005).map(|n| format!("T{n:04}")).collect();
    let results: Vec<(&str, &str, &str)> = names
        .iter()
        .map(|name| ("App.Many", name.as_str(), "NotExecuted"))
        .collect();
    let script = TempDir::new().expect("script directory");
    let path = script.path().join("many.sh");
    std::fs::write(&path, trx("m", &results)).expect("write the script");
    let many = format!(". '{}'", path.display());
    let report = qa_job().report(&[&many, &greets("Passed")], 30);
    let skipped = &report.results[0].skipped_tests;
    assert_eq!(skipped.len(), 1000);
    assert_eq!(skipped[998], "App.Many.T0998");
    assert_eq!(skipped[999], "and 6 more");
}
