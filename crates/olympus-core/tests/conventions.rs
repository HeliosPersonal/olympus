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
        "crates/olympus-core/tests/fixtures/conventions/{name}.toml"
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
    let good = read_text("crates/olympus-core/tests/fixtures/conventions/good.toml");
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
