//! The commands of a check Job on the composed commit, and the report of them. The commands run
//! candidate code, so the report is no proof against a hostile candidate.

use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use olympus_app::agent::ports::{JobWorkspace, WorkspaceError};
use olympus_domain::{
    clock::Clock,
    evidence::{
        CheckReport, CheckResult, CheckSpec, ExitKind, MAX_RUNNER_TAIL_BYTES, MAX_SKIPPED,
        MAX_SKIPPED_CHARS, TrxResult, acceptance_gaps, classify_exit, clean_text, read_trx,
        required_tests,
    },
};
use tokio::io::AsyncReadExt;

use super::{CommandRunner, CommandSpec, GitJobWorkspace, ProcessRunner};

/// What a command sees of the Job, besides where its test results go. Never `CI`: tests that
/// need Docker then skip themselves.
const PASSED_ENV: [&str; 11] = [
    "PATH",
    "HOME",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "NUGET_PACKAGES",
    "DOTNET_CLI_HOME",
    "DOTNET_ROOT",
    "DOTNET_NOLOGO",
    "DOTNET_CLI_TELEMETRY_OPTOUT",
    "NUGET_CERT_REVOCATION_MODE",
];
/// The control plane puts the image here.
const ENVIRONMENT: &str = "check-job";
const MAX_SOURCE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TRX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ChecksError {
    #[error("git: {0}")]
    Workspace(#[from] WorkspaceError),
    #[error("the tree is {actual}, not {expected}")]
    TreeMismatch { expected: String, actual: String },
    #[error("i/o: {0}")]
    Io(#[from] io::Error),
    #[error("the report: {0}")]
    Report(#[from] serde_json::Error),
}

/// The content of a regular file of at most `max` bytes. A link or anything else is nothing.
async fn read_file(path: &Path, max: u64) -> io::Result<Option<String>> {
    let meta = tokio::fs::symlink_metadata(path).await?;
    if !meta.is_file() || meta.len() > max {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    let file = tokio::fs::File::open(path).await?;
    file.take(max).read_to_end(&mut bytes).await?;
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// The entries of a directory in name order.
async fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut reader = tokio::fs::read_dir(dir).await?;
    let mut paths = Vec::new();
    while let Some(entry) = reader.next_entry().await? {
        paths.push(entry.path());
    }
    paths.sort();
    Ok(paths)
}

/// `(path, text)` of every file under the QA paths. Links are not followed.
async fn qa_sources(repo: &Path, qa_paths: &[String]) -> io::Result<Vec<(String, String)>> {
    let mut waiting: VecDeque<PathBuf> = qa_paths
        .iter()
        .map(|path| repo.join(path.trim_end_matches('/')))
        .collect();
    let mut sources = Vec::new();
    while let Some(path) = waiting.pop_front() {
        let meta = match tokio::fs::symlink_metadata(&path).await {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if meta.is_dir() {
            waiting.extend(entries(&path).await?);
        } else if let Some(text) = read_file(&path, MAX_SOURCE_BYTES).await? {
            sources.push((path.to_string_lossy().into_owned(), text));
        }
    }
    Ok(sources)
}

/// The results of every `*.trx` file directly in the directory.
async fn trx_results(dir: &Path) -> io::Result<Vec<TrxResult>> {
    let mut results = Vec::new();
    for path in entries(dir).await? {
        if path.extension().is_some_and(|extension| extension == "trx")
            && let Some(text) = read_file(&path, MAX_TRX_BYTES).await?
        {
            results.extend(read_trx(&text));
        }
    }
    Ok(results)
}

/// The names of the tests that did not run, cut and counted to the limits of a report.
fn skipped(results: &[TrxResult]) -> Vec<String> {
    let mut names: Vec<String> = results
        .iter()
        .filter(|result| result.outcome == "NotExecuted")
        .map(|result| result.test_name.chars().take(MAX_SKIPPED_CHARS).collect())
        .collect();
    names.sort();
    if names.len() > MAX_SKIPPED {
        let more = names.len() - (MAX_SKIPPED - 1);
        names.truncate(MAX_SKIPPED - 1);
        names.push(format!("and {more} more"));
    }
    names
}

struct Checks<'a> {
    spec: &'a CheckSpec,
    workdir: &'a Path,
    env: Vec<(String, String)>,
    clock: &'a dyn Clock,
    started: DateTime<Utc>,
}

fn since(clock: &dyn Clock, start: DateTime<Utc>) -> Duration {
    (clock.now() - start).to_std().unwrap_or_default()
}

impl Checks<'_> {
    /// One command and the results that it wrote.
    async fn command(
        &self,
        index: usize,
        command: &str,
    ) -> Result<(CheckResult, Vec<TrxResult>), ChecksError> {
        let results_dir = self.workdir.join("results").join(index.to_string());
        tokio::fs::create_dir_all(&results_dir).await?;
        let mut result = CheckResult {
            command: command.to_owned(),
            exit_kind: ExitKind::Timeout,
            exit_code: None,
            duration_ms: 0,
            stdout_tail: String::new(),
            stderr_tail: String::new(),
            skipped_tests: Vec::new(),
        };
        let deadline = Duration::from_secs(self.spec.deadline_seconds);
        let left = deadline.saturating_sub(since(self.clock, self.started));
        let limit = left.min(Duration::from_secs(self.spec.command_timeout_seconds));
        if limit.is_zero() {
            return Ok((result, Vec::new()));
        }
        let mut env = self.env.clone();
        env.push(("VSTestLogger".to_owned(), "trx".to_owned()));
        let directory = results_dir.to_string_lossy().into_owned();
        env.push(("VSTestResultsDirectory".to_owned(), directory));
        let spec = CommandSpec {
            program: "/bin/sh".to_owned(),
            args: vec!["-c".to_owned(), command.to_owned()],
            env,
            cwd: self.workdir.join("repo"),
            stdin: Vec::new(),
        };
        let started = self.clock.now();
        let output = ProcessRunner.run(spec, limit).await?;
        result.duration_ms =
            u64::try_from(since(self.clock, started).as_millis()).unwrap_or(u64::MAX);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let said = format!("{stdout}\n{}", output.stderr);
        result.exit_kind = classify_exit(output.exit_code, output.timed_out, &said);
        result.exit_code = output.exit_code;
        result.stdout_tail = clean_text(&stdout, MAX_RUNNER_TAIL_BYTES);
        result.stderr_tail = clean_text(&output.stderr, MAX_RUNNER_TAIL_BYTES);
        let results = trx_results(&results_dir).await?;
        result.skipped_tests = skipped(&results);
        Ok((result, results))
    }
}

/// Clones `<workdir>/input.bundle`, runs every command and writes
/// `<workdir>/report/check-report.json`. The commands may end in any way.
pub async fn run_checks(
    spec: &CheckSpec,
    workdir: &Path,
    host_env: &[(String, String)],
    clock: &dyn Clock,
) -> Result<(), ChecksError> {
    let started = clock.now();
    let env: Vec<(String, String)> = host_env
        .iter()
        .filter(|(name, _)| PASSED_ENV.contains(&name.as_str()))
        .cloned()
        .collect();
    let search_path = env
        .iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.clone());
    let workspace = GitJobWorkspace::default().with_search_path(search_path);
    let repo = workdir.join("repo");
    let bundle = workdir.join("input.bundle");
    workspace
        .clone_bundle(&bundle, &repo, &spec.commit_sha)
        .await?;
    let actual = workspace.head_tree(&repo).await?;
    if actual != spec.tree_sha {
        return Err(ChecksError::TreeMismatch {
            expected: spec.tree_sha.clone(),
            actual,
        });
    }
    // Read before any command, so that nothing a command does changes what is required.
    let required = required_tests(&qa_sources(&repo, &spec.qa_paths).await?);

    let checks = Checks {
        spec,
        workdir,
        env,
        clock,
        started,
    };
    let (mut results, mut tests) = (Vec::new(), Vec::new());
    for (index, command) in spec.commands.iter().enumerate() {
        let (result, ran) = checks.command(index, command).await?;
        results.push(result);
        tests.extend(ran);
    }
    if results
        .iter()
        .all(|result| result.exit_kind == ExitKind::Ok)
    {
        let gaps = acceptance_gaps(&required, &tests);
        if let Some(last) = results.last_mut()
            && !gaps.is_empty()
        {
            last.exit_kind = ExitKind::TestFailed;
            last.exit_code = None;
            let said = format!("acceptance tests did not pass: {}", gaps.join(", "));
            last.stderr_tail = clean_text(&said, MAX_RUNNER_TAIL_BYTES);
        }
    }
    let report = CheckReport {
        environment: ENVIRONMENT.to_owned(),
        results,
    };
    let directory = workdir.join("report");
    tokio::fs::create_dir_all(&directory).await?;
    let bytes = serde_json::to_vec(&report)?;
    tokio::fs::write(directory.join("check-report.json"), bytes).await?;
    Ok(())
}
