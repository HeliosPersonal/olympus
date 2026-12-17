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
    if manifest.get("lints").and_then(|v| v.get("workspace")).and_then(Value::as_bool) != Some(true) {
        violations.push("lints-inherited".to_owned());
    }
    for field in ["edition", "license", "publish"] {
        if manifest.get("package").and_then(|v| v.get(field)).and_then(|v| v.get("workspace")).and_then(Value::as_bool) != Some(true) {
            violations.push("package-inherited".to_owned());
            break;
        }
    }
    let name = manifest.get("package").and_then(|v| v.get("name")).and_then(Value::as_str).unwrap_or("");
    if !name.starts_with("olympus-") { violations.push("crate-name-prefix".to_owned()); }
    let mut bad_deps = false;
    if let Some(tables) = manifest.as_table() {
        for (key, table) in tables {
            if ["dependencies", "dev-dependencies", "build-dependencies"].contains(&key.as_str()) {
                check_deps(table, &mut bad_deps);
            }
            if key == "target" {
                if let Some(targets) = table.as_table() {
                    for target in targets.values() {
                        for dep_key in ["dependencies", "dev-dependencies", "build-dependencies"] {
                            if let Some(deps) = target.get(dep_key) { check_deps(deps, &mut bad_deps); }
                        }
                    }
                }
            }
        }
    }
    if bad_deps { violations.push("deps-from-workspace".to_owned()); }
    violations
}

fn check_deps(table: &Value, bad: &mut bool) {
    if let Some(deps) = table.as_table() {
        for dep in deps.values() {
            if let Some(spec) = dep.as_table() {
                let workspace = spec.get("workspace").and_then(Value::as_bool) == Some(true);
                let path = spec.get("path").and_then(Value::as_str).is_some();
                if !workspace && !path || ["version", "git", "registry"].iter().any(|k| spec.contains_key(*k)) { *bad = true; }
            } else { *bad = true; }
        }
    }
}

fn fixture(name: &str) -> Vec<String> { check_manifest(&read_text(&format!("crates/olympus-core/tests/fixtures/conventions/{name}.toml"))) }

#[test]
fn workspace_members_follow_manifest_rules() {
    for member in ["olympus-core", "olympus-api", "olympus-orchestrator"] {
        assert!(check_manifest(&read_text(&format!("crates/{member}/Cargo.toml"))).is_empty(), "{member}");
    }
}

#[test] fn fixture_good_is_accepted() { assert!(fixture("good").is_empty()); }
#[test] fn fixture_missing_lints_is_rejected() { assert_eq!(fixture("missing_lints"), ["lints-inherited"]); }
#[test] fn fixture_missing_package_inherit_is_rejected() { assert_eq!(fixture("missing_package_inherit"), ["package-inherited"]); }
#[test] fn fixture_inline_version_is_rejected() { assert_eq!(fixture("inline_version"), ["deps-from-workspace"]); }
#[test] fn fixture_bad_name_is_rejected() { assert_eq!(fixture("bad_name"), ["crate-name-prefix"]); }

#[test] fn workspace_lints_match_contract() { let root: Value = toml::from_str(&read_text("Cargo.toml")).expect("root TOML"); assert_eq!(root["workspace"]["lints"]["rust"]["unsafe_code"].as_str(), Some("forbid")); }
#[test] fn clippy_toml_allows_tests() { let c: Value = toml::from_str(&read_text("clippy.toml")).expect("clippy TOML"); assert_eq!(c["msrv"].as_str(), Some("1.90")); for key in ["allow-unwrap-in-tests", "allow-dbg-in-tests", "allow-print-in-tests"] { assert!(c.get(key).is_some(), "{key}"); } }
#[test] fn conventions_doc_has_required_headings() { let doc = read_text("docs/rust-conventions.md"); for h in ["## Workspace layout", "## Dependencies and lints", "## Naming", "## Errors", "## Async and concurrency", "## Logging", "## Tests", "## Unsafe, unwrap and panics", "## For C# developers", "## Review checklist"] { assert!(doc.contains(h), "missing {h}"); } for s in ["Directory.Packages.props", "workspace.dependencies", "cargo deny"] { assert!(doc.contains(s), "missing {s}"); } }
#[test] fn editorconfig_has_required_sections() { let c = read_text(".editorconfig"); for s in ["root = true", "charset = utf-8", "end_of_line = lf", "insert_final_newline = true", "trim_trailing_whitespace = true"] { assert!(c.contains(s), "missing {s}"); } }
