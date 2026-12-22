//! Acceptance tests for the finished migration: the facade crate is gone, the baseline
//! holds no product entries, and the architecture map names every workspace crate (AC-13, T21).
//!
//! These tests read the repository files directly, like the other layout tests.

use std::path::{Path, PathBuf};
use std::process::Command;

use toml::Value;

const THIS_FILE: &str = "crates/olympus-xtask/tests/arch_final.rs";

/// Names that keep the old crate prefix on purpose: they are log targets, not imports.
const RECORDED_NAMES: [&str; 1] = ["olympus_core::telemetry::init"];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root must exist")
}

fn read_text(relative: &str) -> String {
    let path = repo_root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn read_toml(relative: &str) -> Value {
    let text = read_text(relative);
    toml::from_str::<Value>(&text).unwrap_or_else(|e| panic!("{relative} is not valid TOML: {e}"))
}

/// Collects every `.rs` file below `dir`.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("directory must be readable") {
        let path = entry.expect("directory entry must be readable").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

fn workspace_members() -> Vec<String> {
    read_toml("Cargo.toml")
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(Value::as_array)
        .expect("workspace.members must be an array")
        .iter()
        .map(|m| m.as_str().expect("member must be a string").to_owned())
        .collect()
}

#[test]
fn olympus_core_is_gone() {
    let root = repo_root();
    assert!(
        !root.join("crates/olympus-core").exists(),
        "crates/olympus-core must be deleted"
    );

    let mut offenders = Vec::new();
    for member in std::fs::read_dir(root.join("crates")).expect("crates directory") {
        let member = member.expect("directory entry").path();
        for sub in ["src", "tests", "examples"] {
            let dir = member.join(sub);
            if !dir.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            rust_files(&dir, &mut files);
            for file in files {
                let relative = file
                    .strip_prefix(&root)
                    .expect("file under repository root")
                    .to_string_lossy()
                    .replace('\\', "/");
                if relative == THIS_FILE {
                    continue;
                }
                let text = std::fs::read_to_string(&file)
                    .unwrap_or_else(|e| panic!("cannot read {relative}: {e}"));
                let text = RECORDED_NAMES
                    .iter()
                    .fold(text, |text, name| text.replace(name, ""));
                if text.contains("olympus_core::") {
                    offenders.push(relative);
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "no source may still name olympus_core::: {offenders:?}"
    );
}

#[test]
fn baseline_has_no_product_entries() {
    let baseline = read_toml("tools/arch/baseline.toml");
    let allow = baseline
        .get("allow")
        .and_then(Value::as_array)
        .expect("baseline must hold [[allow]] entries");

    let field = |entry: &Value, key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let mut product: Vec<String> = Vec::new();
    for entry in allow {
        let path = field(entry, "path");
        if !path.starts_with("crates/olympus-xtask/") || field(entry, "rule") != "src-file-size" {
            product.push(format!("{} {path}", field(entry, "rule")));
        }
    }
    assert!(
        product.is_empty(),
        "the baseline may only hold olympus-xtask src-file-size entries, found: {product:?}"
    );
    assert_eq!(
        allow.len(),
        2,
        "exactly the two olympus-xtask src-file-size entries must remain"
    );
}

#[test]
fn architecture_map_names_every_crate() {
    let map = read_text("docs/architecture-map.md");
    for member in workspace_members() {
        let name = member.rsplit('/').next().expect("member path has a name");
        assert!(
            map.contains(name),
            "docs/architecture-map.md must name the workspace crate {name}"
        );
    }
}

#[test]
fn task_route_tests_pass() {
    let output = Command::new("node")
        .args(["--test", "tools/sdd/task-route.test.js"])
        .current_dir(repo_root())
        .output()
        .expect("node must be installed to run the task-route tests");
    assert!(
        output.status.success(),
        "node --test tools/sdd/task-route.test.js failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
