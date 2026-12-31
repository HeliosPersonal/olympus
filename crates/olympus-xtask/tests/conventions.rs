//! Acceptance tests for workspace conventions (T16).

use std::path::{Path, PathBuf};

use toml::Value;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root must exist")
}

fn read_text(relative: &str) -> String {
    std::fs::read_to_string(repo_root().join(relative))
        .unwrap_or_else(|e| panic!("cannot read {relative}: {e}"))
}

/// Returns the manifest rule identifiers violated by TOML text.
pub fn check_manifest(text: &str) -> Vec<String> {
    let manifest = match toml::from_str::<Value>(text) {
        Ok(value) => value,
        Err(_) => return vec!["invalid-manifest".to_owned()],
    };
    let mut violations = Vec::new();
    if manifest
        .get("lints")
        .and_then(|v| v.get("workspace"))
        .and_then(Value::as_bool)
        != Some(true)
    {
        violations.push("lints-inherited".to_owned());
    }
    for field in ["edition", "license", "publish"] {
        if manifest
            .get("package")
            .and_then(|v| v.get(field))
            .and_then(|v| v.get("workspace"))
            .and_then(Value::as_bool)
            != Some(true)
        {
            violations.push("package-inherited".to_owned());
            break;
        }
    }
    let name = manifest
        .get("package")
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !name.starts_with("olympus-") {
        violations.push("crate-name-prefix".to_owned());
    }
    let mut bad_deps = false;
    if let Some(tables) = manifest.as_table() {
        for (key, table) in tables {
            if ["dependencies", "dev-dependencies", "build-dependencies"].contains(&key.as_str()) {
                check_deps(table, &mut bad_deps);
            }
            if key == "target"
                && let Some(targets) = table.as_table()
            {
                for target in targets.values() {
                    for dep_key in ["dependencies", "dev-dependencies", "build-dependencies"] {
                        if let Some(deps) = target.get(dep_key) {
                            check_deps(deps, &mut bad_deps);
                        }
                    }
                }
            }
        }
    }
    if bad_deps {
        violations.push("deps-from-workspace".to_owned());
    }
    violations
}

fn check_deps(table: &Value, bad: &mut bool) {
    if let Some(deps) = table.as_table() {
        for dep in deps.values() {
            if let Some(spec) = dep.as_table() {
                let workspace = spec.get("workspace").and_then(Value::as_bool) == Some(true);
                let path = spec
                    .get("path")
                    .and_then(Value::as_str)
                    .is_some_and(|path| {
                        path == "."
                            || path.strip_prefix("../").is_some_and(|name| {
                                let root: Value =
                                    toml::from_str(include_str!("../../../Cargo.toml"))
                                        .expect("root manifest");
                                root["workspace"]["members"]
                                    .as_array()
                                    .expect("members")
                                    .iter()
                                    .any(|member| {
                                        member.as_str() == Some(&format!("crates/{name}"))
                                    })
                            })
                    });
                if (!path && (!workspace || spec.contains_key("path")))
                    || ["version", "git", "registry"]
                        .iter()
                        .any(|k| spec.contains_key(*k))
                {
                    *bad = true;
                }
            } else {
                *bad = true;
            }
        }
    }
}

fn fixture(name: &str) -> Vec<String> {
    check_manifest(&read_text(&format!(
        "crates/olympus-xtask/tests/fixtures/conventions/{name}.toml"
    )))
}

#[test]
fn workspace_members_follow_manifest_rules() {
    for entry in std::fs::read_dir(repo_root().join("crates")).expect("crates directory") {
        let entry = entry.expect("directory entry");
        let member = entry.file_name().to_string_lossy().into_owned();
        if !entry.path().join("Cargo.toml").is_file() {
            continue;
        }
        assert!(
            check_manifest(&read_text(&format!("crates/{member}/Cargo.toml"))).is_empty(),
            "{member}"
        );
    }
}

#[test]
fn fixture_good_is_accepted() {
    assert!(fixture("good").is_empty());
}
#[test]
fn fixture_missing_lints_is_rejected() {
    assert_eq!(fixture("missing_lints"), ["lints-inherited"]);
}
#[test]
fn fixture_missing_package_inherit_is_rejected() {
    assert_eq!(fixture("missing_package_inherit"), ["package-inherited"]);
}
#[test]
fn fixture_inline_version_is_rejected() {
    assert_eq!(fixture("inline_version"), ["deps-from-workspace"]);
}
#[test]
fn fixture_bad_name_is_rejected() {
    assert_eq!(fixture("bad_name"), ["crate-name-prefix"]);
}

#[test]
fn dependency_path_must_name_a_workspace_member() {
    let good = read_text("crates/olympus-xtask/tests/fixtures/conventions/good.toml");
    let invalid = good.replace("workspace = true }", "path = \"../not-a-member\" }");
    assert_eq!(check_manifest(&invalid), ["deps-from-workspace"]);
    let invalid_with_workspace = good.replace(
        "workspace = true }",
        "workspace = true, path = \"../not-a-member\" }",
    );
    assert_eq!(
        check_manifest(&invalid_with_workspace),
        ["deps-from-workspace"]
    );
}

#[test]
fn workspace_lints_match_contract() {
    let root: Value = toml::from_str(&read_text("Cargo.toml")).expect("root TOML");
    let expected: Value = toml::from_str(
        r#"
[rust]
unsafe_code = "forbid"
rust_2018_idioms = { level = "warn", priority = -1 }
[clippy]
all = { level = "warn", priority = -1 }
unwrap_used = "warn"
dbg_macro = "warn"
todo = "warn"
unimplemented = "warn"
print_stdout = "warn"
print_stderr = "warn"
disallowed_methods = "deny"
await_holding_lock = "deny"
await_holding_refcell_ref = "deny"
let_underscore_future = "warn"
mem_forget = "warn"
exit = "warn"
wildcard_imports = "warn"
rc_mutex = "warn"
"#,
    )
    .expect("lint contract");
    assert_eq!(root["workspace"]["lints"], expected);
}
#[test]
fn clippy_toml_disallows_the_listed_calls() {
    let c: Value = toml::from_str(&read_text("clippy.toml")).expect("clippy TOML");
    let expected: Value = toml::from_str(
        r#"
[[disallowed-methods]]
path = "chrono::Utc::now"
reason = "inject a Clock; see docs/rust-architecture.md"
[[disallowed-methods]]
path = "std::time::SystemTime::now"
reason = "inject a Clock"
[[disallowed-methods]]
path = "std::env::var"
reason = "read configuration through a from_lookup function"
[[disallowed-methods]]
path = "std::env::var_os"
reason = "read configuration through a from_lookup function"
[[disallowed-methods]]
path = "std::process::exit"
reason = "return ExitCode from main"
[[disallowed-methods]]
path = "tokio::spawn"
reason = "spawn only where an owner cancels the task"
"#,
    )
    .expect("expected disallowed methods");
    assert_eq!(
        c.get("disallowed-methods"),
        expected.get("disallowed-methods")
    );
}
#[test]
fn await_holding_lock_is_denied() {
    let root: Value = toml::from_str(&read_text("Cargo.toml")).expect("root TOML");
    assert_eq!(
        root["workspace"]["lints"]["clippy"]["await_holding_lock"].as_str(),
        Some("deny")
    );
}
#[test]
fn await_holding_refcell_ref_is_denied() {
    let root: Value = toml::from_str(&read_text("Cargo.toml")).expect("root TOML");
    assert_eq!(
        root["workspace"]["lints"]["clippy"]["await_holding_refcell_ref"].as_str(),
        Some("deny")
    );
}
#[test]
fn clippy_toml_allows_tests() {
    let c: Value = toml::from_str(&read_text("clippy.toml")).expect("clippy TOML");
    assert_eq!(c["msrv"].as_str(), Some("1.90"));
    for key in [
        "allow-unwrap-in-tests",
        "allow-dbg-in-tests",
        "allow-print-in-tests",
    ] {
        assert_eq!(c.get(key).and_then(Value::as_bool), Some(true), "{key}");
    }
}
#[test]
fn conventions_doc_has_required_headings() {
    let doc = read_text("docs/rust-conventions.md");
    let expected = [
        "## Workspace layout",
        "## Dependencies and lints",
        "## Naming",
        "## Errors",
        "## Async and concurrency",
        "## Logging",
        "## Tests",
        "## Unsafe, unwrap and panics",
        "## For C# developers",
        "## Review checklist",
    ];
    let headings: Vec<_> = doc.lines().filter(|line| line.starts_with("## ")).collect();
    assert_eq!(headings, expected);
    for s in [
        "Directory.Packages.props",
        "workspace.dependencies",
        "cargo deny",
    ] {
        assert!(doc.contains(s), "missing {s}");
    }
}
#[test]
fn editorconfig_has_required_sections() {
    let c = read_text(".editorconfig");
    for section in [
        "root = true",
        "[*]\ncharset = utf-8\nend_of_line = lf\ninsert_final_newline = true\ntrim_trailing_whitespace = true",
        "[*.rs]\nindent_size = 4",
        "[*.{toml,yml,yaml,json,md}]\nindent_size = 2",
    ] {
        assert!(c.contains(section), "missing {section}");
    }
}

#[test]
fn agents_md_points_to_the_architecture_rules() {
    let doc = read_text("AGENTS.md");
    for required in [
        "docs/rust-architecture.md",
        "cargo xtask check",
        "tools/arch/rules.toml",
        "crates/olympus-xtask/",
        "## Architecture rules",
    ] {
        assert!(doc.contains(required), "missing {required}");
    }
}

#[test]
fn ci_workflows_are_the_named_files() {
    assert!(!repo_root().join(".github/workflows/ci.yml").exists());
    for (file, name, jobs) in [
        (
            "rust.yml",
            "Rust",
            vec![
                ("format", "Check formatting", 10),
                ("lint", "Lint with clippy", 30),
                ("build", "Build the workspace without test features", 30),
                (
                    "test",
                    "Test with PostgreSQL and Azurite (${{ matrix.group }})",
                    20,
                ),
                ("architecture", "Check architecture rules", 10),
            ],
        ),
        (
            "sdd.yml",
            "SDD tooling",
            vec![("task-routing", "Test task routing and card manifests", 10)],
        ),
        (
            "portal.yml",
            "Portal",
            vec![("portal", "Build and test the portal", 30)],
        ),
        (
            "supply-chain.yml",
            "Supply chain",
            vec![
                ("policy", "Check dependency policy", 15),
                ("advisories", "Audit security advisories", 15),
            ],
        ),
        (
            "workflows.yml",
            "Workflow files",
            vec![
                ("actionlint", "Lint workflow files", 10),
                ("zizmor", "Audit workflows with zizmor", 10),
            ],
        ),
    ] {
        let text = read_text(&format!(".github/workflows/{file}"));
        assert!(
            text.lines().any(|line| line == format!("name: {name}")),
            "{file}"
        );
        for (id, name, timeout) in jobs {
            let job = text
                .split(&format!("  {id}:\n"))
                .nth(1)
                .expect("job exists");
            let job = job
                .lines()
                .take_while(|line| !line.starts_with("  ") || line.starts_with("    "))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(job.contains(&format!("name: {name}")), "{file}: {id}");
            assert!(
                job.contains(&format!("timeout-minutes: {timeout}")),
                "{file}: {id}"
            );
        }
    }
    let baseline: Value = toml::from_str(&read_text("tools/arch/baseline.toml")).expect("baseline");
    assert!(
        baseline["allow"]
            .as_array()
            .expect("entries")
            .iter()
            .all(|e| !e["rule"].as_str().expect("rule").starts_with("ci-"))
    );
}

#[test]
fn workflows_keep_the_required_checks() {
    let rust = read_text(".github/workflows/rust.yml");
    let rust_test_groups = read_text("tools/sdd/rust-test-group.sh");
    let portal = read_text(".github/workflows/portal.yml");
    let supply = read_text(".github/workflows/supply-chain.yml");
    let workflow = read_text(".github/workflows/workflows.yml");
    for (text, required) in [
        (
            &rust,
            vec![
                "cargo fmt --all -- --check",
                "cargo clippy --workspace --all-targets --locked -- -D warnings",
                "cargo build --workspace --locked",
                "postgres-fixture.sh tools/sdd/rust-test-group.sh",
                "fail-fast: false",
                "group: [api, api-rework, api-delivery, api-backup, orchestrator, orchestrator-runtime, orchestrator-approval, e2e-agent, e2e-release, workspace, toolchain-image]",
                "mcr.microsoft.com/azure-storage/azurite:3.35.0@sha256:647c63a91102a9d8e8000aab803436e1fc85fbb285e7ce830a82ee5d6661cf37",
                "http://127.0.0.1:10000/devstoreaccount1",
            ],
        ),
        (
            &rust_test_groups,
            vec![
                "run_remaining \"$api\"",
                "run_remaining \"$orchestrator\"",
                "cargo test --locked --package \"$package\" --doc",
                "cargo test --locked --workspace --exclude \"$api\" --exclude \"$orchestrator\"",
                "cargo test --locked --package olympus-runner --test toolchain_image",
            ],
        ),
        (
            &supply,
            vec!["cargo deny --locked check", "cargo audit --deny warnings"],
        ),
        (
            &workflow,
            vec![
                "https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_linux_amd64.tar.gz",
                "8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8",
                "sha256sum -c -",
                "./actionlint",
                "taiki-e/install-action@501bf3595e5fdb7b77ce4ef5d2296dfecfe6602c # v2.91.3",
                "tool: zizmor@1.33.1",
                "zizmor --min-severity medium .github/workflows",
            ],
        ),
    ] {
        for item in required {
            assert!(text.contains(item), "missing {item}");
        }
    }
    let mut remaining = portal.as_str();
    for item in [
        "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1",
        "actions/setup-node@8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce # v7.2.0",
        "node-version: 24",
        "npm --prefix portal ci",
        "npx --prefix portal playwright install --with-deps chromium",
        "npm --prefix portal run build",
        "npm --prefix portal test",
        "npm --prefix portal run e2e",
    ] {
        remaining = remaining.split_once(item).expect(item).1;
    }
    for (text, pin) in [
        (
            &rust,
            "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0 # v2.9.3",
        ),
        (
            &supply,
            "taiki-e/install-action@501bf3595e5fdb7b77ce4ef5d2296dfecfe6602c # v2.91.3",
        ),
    ] {
        assert!(text.contains(pin));
    }
    for text in [&rust, &portal, &supply, &workflow] {
        assert!(
            text.contains("actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1")
        );
    }
}

#[test]
fn test_job_summarizes_and_uploads_logs() {
    let text = read_text(".github/workflows/rust.yml");
    let job = text.split("  test:\n").nth(1).expect("test job");
    let command = "tools/sdd/rust-test-group.sh \"$TEST_GROUP\" 2>&1 | tee test.log";
    for expected in [
        command,
        "Summarize test results",
        "if: always()",
        "test-summary --deny-ignored < test.log >> \"$GITHUB_STEP_SUMMARY\"",
        "Upload the test log",
        "actions/upload-artifact@",
        "name: test-log-${{ matrix.group }}",
        "if: failure()",
        "retention-days: 7",
    ] {
        assert!(job.contains(expected), "missing {expected}");
    }
    let test = job.find(command).expect("test command");
    let summary = job.find("Summarize test results").expect("summary step");
    let upload = job.find("Upload the test log").expect("upload step");
    assert!(test < summary && summary < upload);
}

#[test]
fn format_job_annotates_the_fix() {
    let text = read_text(".github/workflows/rust.yml");
    assert!(text.contains("::error title=Formatting::Run 'cargo fmt --all' and commit the result"));
}

#[test]
fn lint_job_writes_a_summary() {
    let text = read_text(".github/workflows/rust.yml");
    let job = text
        .split("  lint:\n")
        .nth(1)
        .expect("lint job")
        .split("  build:\n")
        .next()
        .expect("lint section");
    for expected in [
        "if: always()",
        "rustc --version",
        "GITHUB_STEP_SUMMARY",
        "Clippy ran with -D warnings on all targets",
    ] {
        assert!(job.contains(expected), "missing {expected}");
    }
}

#[test]
fn portal_uploads_report_on_failure() {
    let text = read_text(".github/workflows/portal.yml");
    for expected in [
        "portal-e2e-report",
        "portal/playwright-report/",
        "portal/test-results/",
        "if: failure()",
        "retention-days: 7",
    ] {
        assert!(text.contains(expected), "missing {expected}");
    }
}

#[test]
fn supply_chain_jobs_write_tool_versions() {
    let text = read_text(".github/workflows/supply-chain.yml");
    for expected in [
        "cargo deny --version",
        "cargo audit --version",
        "GITHUB_STEP_SUMMARY",
    ] {
        assert!(text.contains(expected), "missing {expected}");
    }
}

#[test]
fn advisory_ignores_match_between_deny_and_audit() {
    use std::collections::BTreeSet;
    let deny: Value = toml::from_str(&read_text("deny.toml")).expect("deny TOML");
    let audit: Value = toml::from_str(&read_text(".cargo/audit.toml")).expect("audit TOML");
    let deny_ids: BTreeSet<_> = deny["advisories"]["ignore"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap())
        .collect();
    let audit_ids: BTreeSet<_> = audit["advisories"]["ignore"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    let expected = BTreeSet::from([
        "RUSTSEC-2026-0543",
        "RUSTSEC-2023-0071",
        "RUSTSEC-2026-0459",
    ]);
    assert_eq!(deny_ids, expected);
    assert_eq!(audit_ids, expected);
}

#[test]
fn supply_chain_workflow_pins_tools_and_has_a_schedule() {
    let text = read_text(".github/workflows/supply-chain.yml");
    for item in [
        "pull_request:",
        "push:",
        "branches: [main]",
        "schedule:",
        "cron: \"17 5 * * 1\"",
        "workflow_dispatch:",
        "cargo-deny@0.21.0",
        "cargo-audit@0.23.0",
    ] {
        assert!(text.contains(item), "missing {item}");
    }
    assert!(!text.contains("--ignore"));
}

#[test]
fn dependabot_groups_updates_with_conventional_prefix() {
    let text = read_text(".github/dependabot.yml");
    let entries: Vec<_> = text.split("  - package-ecosystem: ").skip(1).collect();
    assert_eq!(entries.len(), 4);
    for (ecosystem, directory, group) in [
        ("cargo", "/", "rust-minor-and-patch"),
        ("npm", "/portal", "portal-minor-and-patch"),
        ("github-actions", "/", "actions"),
    ] {
        let entry = entries
            .iter()
            .find(|e| e.lines().next() == Some(ecosystem))
            .expect(ecosystem);
        for item in [
            format!("directory: {directory}"),
            "interval: weekly".into(),
            "groups:".into(),
            format!("{group}:"),
            "prefix: \"chore\"".into(),
            "open-pull-requests-limit: 5".into(),
        ] {
            assert!(entry.contains(&item), "{ecosystem}: {item}");
        }
        if ecosystem == "github-actions" {
            let group_section = entry
                .split("      actions:\n")
                .nth(1)
                .expect("actions group");
            assert_eq!(
                group_section.trim(),
                "update-types: [\"major\", \"minor\", \"patch\"]"
            );
        } else {
            let group_section = entry
                .split(&format!("{group}:"))
                .nth(1)
                .unwrap()
                .split("commit-message:")
                .next()
                .unwrap();
            assert!(group_section.contains("minor"));
            assert!(group_section.contains("patch"));
            assert_eq!(
                group_section
                    .lines()
                    .filter(|l| l.trim_start().starts_with("- "))
                    .count(),
                2
            );
        }
    }
    let docker = entries
        .iter()
        .find(|e| e.lines().next() == Some("docker-compose"))
        .unwrap();
    assert_eq!(
        docker.trim(),
        "docker-compose\n    directory: /\n    schedule:\n      interval: weekly"
    );
}

#[test]
fn pull_request_paths_cover_their_workflow_inputs() {
    let cases = [
        (
            "rust.yml",
            &[
                "crates/**",
                "migrations/**",
                "tools/**",
                "Cargo.toml",
                "Cargo.lock",
                "rust-toolchain.toml",
                "clippy.toml",
                "rustfmt.toml",
                "deny.toml",
                ".cargo/**",
                "docs/rust-conventions.md",
                "docs/ci.md",
                ".editorconfig",
                "AGENTS.md",
                ".github/**",
            ][..],
        ),
        (
            "portal.yml",
            &["portal/**", ".github/workflows/portal.yml"][..],
        ),
        (
            "supply-chain.yml",
            &[
                "Cargo.toml",
                "Cargo.lock",
                "deny.toml",
                ".cargo/**",
                "portal/package*.json",
                ".github/workflows/supply-chain.yml",
            ][..],
        ),
        ("workflows.yml", &[".github/**"][..]),
        (
            "sdd.yml",
            &["tools/sdd/**", "docs/**", ".github/workflows/sdd.yml"][..],
        ),
    ];
    for (file, expected_paths) in cases {
        let text = read_text(&format!(".github/workflows/{file}"));
        let trigger = text.split("\non:\n").nth(1).expect("on trigger");
        let pr = trigger.split("\n  push:").next().expect("push trigger");
        for path in expected_paths {
            assert!(
                pr.lines().any(|line| line.trim() == format!("- {path}")),
                "{file} missing PR path {path}"
            );
        }
        let push = trigger.split("\n  push:").nth(1).expect("push trigger");
        let push = push.split("\n\n").next().unwrap_or(push);
        assert!(!push.contains("paths:"), "{file} filters pushes");
    }
}

#[test]
fn rust_cache_is_saved_only_on_main() {
    let text = read_text(".github/workflows/rust.yml");
    assert_eq!(text.matches("Swatinem/rust-cache@").count(), 3);
    let jobs = [
        ("format", "lint", ""),
        ("lint", "build", "check"),
        ("build", "test", "check"),
        ("test", "release-tooling", "test-${{ matrix.cache }}"),
    ];
    for (job_name, next_job, key) in jobs {
        if job_name == "format" {
            let job = text
                .split("  format:\n")
                .nth(1)
                .unwrap()
                .split("\n  lint:")
                .next()
                .unwrap();
            assert!(!job.contains("Swatinem/rust-cache"));
            continue;
        }
        let job = text
            .split(&format!("  {job_name}:\n"))
            .nth(1)
            .expect(job_name);
        let job = job.split(&format!("\n  {next_job}:")).next().unwrap_or(job);
        assert_eq!(job.matches("Swatinem/rust-cache@").count(), 1, "{job_name}");
        assert!(
            job.contains("Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0 # v2.9.3"),
            "{job_name} pin"
        );
        assert!(
            job.contains(&format!("shared-key: {key}")),
            "{job_name} key"
        );
        let save = if job_name == "test" {
            // One group of each shared cache saves it.
            "save-if: ${{ github.ref == 'refs/heads/main' && matrix.group == matrix.cache }}"
        } else {
            "save-if: ${{ github.ref == 'refs/heads/main' }}"
        };
        assert!(job.contains(save), "{job_name} save policy");
    }
}

#[test]
fn portal_workflow_caches_npm_and_playwright() {
    let text = read_text(".github/workflows/portal.yml");
    for item in [
        "cache: npm",
        "cache-dependency-path: portal/package-lock.json",
        "~/.cache/ms-playwright",
        "playwright-${{ runner.os }}-${{ hashFiles('portal/package-lock.json') }}",
    ] {
        assert!(text.contains(item), "missing {item}");
    }
}

#[test]
fn ci_runs_architecture_and_sdd_checks() {
    let rust = read_text(".github/workflows/rust.yml");
    let job = rust
        .split("  architecture:\n")
        .nth(1)
        .expect("architecture job");
    let job = job
        .lines()
        .take_while(|line| !line.starts_with("  ") || line.starts_with("    "))
        .collect::<Vec<_>>()
        .join("\n");
    for item in [
        "fetch-depth: 0",
        "persist-credentials: false",
        "cargo xtask arch --against origin/main",
    ] {
        assert!(job.contains(item), "missing {item}");
    }
    let sdd = read_text(".github/workflows/sdd.yml");
    for item in [
        "actions/setup-node@8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce # v7.2.0",
        "node-version: 24",
        "Run the SDD tooling tests",
        "node --test tools/sdd/task-route.test.js",
    ] {
        assert!(sdd.contains(item), "missing {item}");
    }
}

#[test]
fn ci_docs_list_every_workflow() {
    let doc = read_text("docs/ci.md");
    let headings: Vec<_> = doc.lines().filter(|line| line.starts_with("## ")).collect();
    assert_eq!(
        headings,
        [
            "## Workflows",
            "## Naming rules",
            "## Run the checks locally",
            "## Add or change a job",
            "## Protected files and owners"
        ]
    );
    for entry in std::fs::read_dir(repo_root().join(".github/workflows")).expect("workflows") {
        let name = entry
            .expect("entry")
            .file_name()
            .to_string_lossy()
            .into_owned();
        assert!(doc.contains(&name), "missing {name}");
    }
}

#[test]
fn codeowners_cover_protected_paths() {
    let owners = read_text(".github/CODEOWNERS");
    for path in [
        ".github/",
        "AGENTS.md",
        "CLAUDE.md",
        "tools/arch/rules.toml",
        "clippy.toml",
        "crates/olympus-xtask/",
        ".claude/settings.json",
        "docs/rust-architecture.md",
        "docs/ci.md",
    ] {
        assert!(
            owners
                .lines()
                .any(|line| line.split_whitespace().collect::<Vec<_>>()
                    == [path, "@ViacheslavMelnichenko"]),
            "missing {path}"
        );
    }
}

#[test]
fn pull_request_template_has_evidence_sections() {
    let template = read_text(".github/pull_request_template.md");
    for heading in [
        "## Task",
        "## Result",
        "## Verification",
        "## Skipped or unavailable",
        "## Baseline",
        "## Protected files",
        "## Follow-up",
        "## Usage",
    ] {
        assert!(
            template.lines().any(|line| line == heading),
            "missing {heading}"
        );
    }
}
