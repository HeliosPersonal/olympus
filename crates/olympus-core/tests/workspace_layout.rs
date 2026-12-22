//! Acceptance tests for the Rust workspace layout, toolchain pin and lint policy (AC-01, T1).
//!
//! These tests read the repository files directly. They pin the layout that
//! `docs/features/rust-core/tasks/t1.md` (Contract) declares.

use std::path::{Path, PathBuf};
use std::process::Command;

use toml::Value;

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

/// Walks a dotted key path such as `["workspace", "package", "edition"]`.
fn at<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .try_fold(value, |current, key| current.get(*key))
}

fn str_at<'a>(value: &'a Value, keys: &[&str]) -> &'a str {
    at(value, keys)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("missing string key {}", keys.join(".")))
}

fn string_array(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("expected an array")
        .iter()
        .map(|v| v.as_str().expect("expected a string element").to_owned())
        .collect()
}

const MEMBERS: [&str; 10] = [
    "crates/olympus-app",
    "crates/olympus-postgres",
    "crates/olympus-testkit",
    "crates/olympus-blobstore",
    "crates/olympus-domain",
    "crates/olympus-core",
    "crates/olympus-api",
    "crates/olympus-orchestrator",
    "crates/olympus-xtask",
    "crates/olympus-platform",
];

const RESERVED: [&str; 3] = ["olympus-runner", "olympus-telegram", "olympus-migrate"];

#[test]
fn workspace_builds_both_binaries() {
    // A nested `cargo build` cannot run inside `cargo test`, so the binary
    // declarations are checked statically. The process tests in
    // olympus-api and olympus-orchestrator spawn the built binaries through
    // CARGO_BIN_EXE_*, which fails to compile unless both binaries exist.
    for (crate_dir, package, bin) in [
        ("crates/olympus-api", "olympus-api", "olympus-api"),
        (
            "crates/olympus-orchestrator",
            "olympus-orchestrator",
            "olympus-orchestrator",
        ),
    ] {
        let manifest = read_toml(&format!("{crate_dir}/Cargo.toml"));
        assert_eq!(str_at(&manifest, &["package", "name"]), package);
        assert!(
            repo_root().join(crate_dir).join("src/main.rs").is_file(),
            "{crate_dir} must have src/main.rs for the `{bin}` binary"
        );
    }
    assert!(
        repo_root().join("crates/olympus-core/src/lib.rs").is_file(),
        "olympus-core must be a library crate"
    );
}

#[test]
fn workspace_layout_matches_contract() {
    let root = read_toml("Cargo.toml");

    assert_eq!(str_at(&root, &["workspace", "resolver"]), "3");
    let members = string_array(at(&root, &["workspace", "members"]).expect("members"));
    assert_eq!(
        members, MEMBERS,
        "workspace members must be exactly the eight crates"
    );

    assert_eq!(str_at(&root, &["workspace", "package", "edition"]), "2024");
    assert_eq!(
        str_at(&root, &["workspace", "package", "license"]),
        "UNLICENSED"
    );
    assert_eq!(
        at(&root, &["workspace", "package", "publish"]).and_then(Value::as_bool),
        Some(false)
    );

    assert_eq!(
        at(&root, &["workspace", "lints", "rust", "unsafe_code"]).and_then(Value::as_str),
        Some("forbid")
    );
    let clippy_all = at(&root, &["workspace", "lints", "clippy", "all"])
        .expect("workspace.lints.clippy.all must be set");
    assert_eq!(str_at(clippy_all, &["level"]), "warn");
    assert_eq!(
        clippy_all.get("priority").and_then(Value::as_integer),
        Some(-1)
    );

    let deps = at(&root, &["workspace", "dependencies"]).expect("workspace.dependencies");
    for name in [
        "axum",
        "tokio",
        "serde",
        "serde_json",
        "serde-saphyr",
        "granit-parser",
        "thiserror",
        "chrono",
        "uuid",
        "tracing",
        "tracing-subscriber",
        "sqlx",
        "nix",
        "syn",
        "proc-macro2",
    ] {
        assert!(
            deps.get(name).is_some(),
            "workspace.dependencies must declare {name}"
        );
    }
    assert_eq!(
        str_at(deps, &["nix", "version"]),
        "0.29",
        "nix must be pinned to 0.29 for SIGTERM process tests"
    );

    for member in MEMBERS {
        let manifest = read_toml(&format!("{member}/Cargo.toml"));
        assert_eq!(
            at(&manifest, &["lints", "workspace"]).and_then(Value::as_bool),
            Some(true),
            "{member} must set [lints] workspace = true"
        );
    }

    // olympus-core is the only crate with domain code and must not depend on
    // the two process crates, in any dependency table.
    let core = read_toml("crates/olympus-core/Cargo.toml");
    let mut core_deps: Vec<String> = Vec::new();
    for table in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = core.get(table).and_then(Value::as_table) {
            core_deps.extend(t.keys().cloned());
        }
    }
    if let Some(targets) = core.get("target").and_then(Value::as_table) {
        for target in targets.values() {
            for table in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(t) = target.get(table).and_then(Value::as_table) {
                    core_deps.extend(t.keys().cloned());
                }
            }
        }
    }
    assert!(
        !core_deps.iter().any(|d| d == "olympus-api"),
        "olympus-core depends on olympus-api"
    );
    assert!(
        !core_deps.iter().any(|d| d == "olympus-orchestrator"),
        "olympus-core depends on olympus-orchestrator"
    );
}

#[test]
fn toolchain_is_pinned() {
    let toolchain = read_toml("rust-toolchain.toml");
    let channel = str_at(&toolchain, &["toolchain", "channel"]);
    let parts: Vec<&str> = channel.split('.').collect();
    assert!(
        parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
        "channel must be an exact X.Y.Z version, got {channel:?}"
    );
    assert_eq!(channel, "1.90.0");

    let components =
        string_array(at(&toolchain, &["toolchain", "components"]).expect("components"));
    assert!(components.contains(&"rustfmt".to_owned()));
    assert!(components.contains(&"clippy".to_owned()));
    assert_eq!(str_at(&toolchain, &["toolchain", "profile"]), "minimal");

    let tracked = Command::new("git")
        .args(["ls-files", "--error-unmatch", "Cargo.lock"])
        .current_dir(repo_root())
        .output()
        .expect("git must be available");
    assert!(
        tracked.status.success(),
        "Cargo.lock must be committed: {}",
        String::from_utf8_lossy(&tracked.stderr)
    );

    let gitignore = read_text(".gitignore");
    assert!(
        gitignore.lines().any(|l| l.trim() == "target/"),
        ".gitignore must ignore target/"
    );
    assert!(
        !gitignore
            .lines()
            .any(|l| l.trim().trim_end_matches('/') == "Cargo.lock"),
        ".gitignore must not ignore Cargo.lock"
    );
}

#[test]
fn lint_and_policy_files_match_contract() {
    let rustfmt = read_toml("rustfmt.toml");
    assert_eq!(str_at(&rustfmt, &["edition"]), "2024");
    assert_eq!(
        at(&rustfmt, &["max_width"]).and_then(Value::as_integer),
        Some(100)
    );

    let clippy = read_toml("clippy.toml");
    assert_eq!(str_at(&clippy, &["msrv"]), "1.90");

    let deny = read_toml("deny.toml");
    assert_eq!(
        at(&deny, &["advisories", "version"]).and_then(Value::as_integer),
        Some(2)
    );
    assert_eq!(str_at(&deny, &["advisories", "yanked"]), "deny");
    assert_eq!(
        string_array(at(&deny, &["licenses", "allow"]).expect("licenses.allow")),
        [
            "MIT",
            "Apache-2.0",
            "BSD-2-Clause",
            "BSD-3-Clause",
            "ISC",
            "Unicode-3.0",
            "Zlib",
            "MPL-2.0",
            "CC0-1.0",
            "CDLA-Permissive-2.0",
            "OpenSSL",
        ]
    );
    assert_eq!(str_at(&deny, &["bans", "multiple-versions"]), "warn");
    assert_eq!(str_at(&deny, &["bans", "wildcards"]), "deny");
    assert_eq!(str_at(&deny, &["sources", "unknown-registry"]), "deny");
    assert_eq!(str_at(&deny, &["sources", "unknown-git"]), "deny");

    // The TLS stack must use the ring provider, never aws-lc-rs.
    let lock = read_text("Cargo.lock");
    assert!(
        !lock.contains("name = \"aws-lc-rs\""),
        "Cargo.lock must not contain aws-lc-rs; select the ring provider"
    );
}

#[test]
fn reserved_crates_declared() {
    let root = read_toml("Cargo.toml");
    let reserved = string_array(
        at(
            &root,
            &["workspace", "metadata", "olympus", "reserved_crates"],
        )
        .expect("workspace.metadata.olympus.reserved_crates"),
    );
    assert_eq!(reserved, RESERVED);

    for name in RESERVED {
        assert!(
            !repo_root().join("crates").join(name).exists(),
            "reserved crate {name} must not exist under crates/ yet"
        );
    }
}

/// Returns the first line that is neither blank, a comment, nor part of a `pub use` item.
fn first_non_facade_line(text: &str) -> Option<&str> {
    let mut in_use = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if in_use {
            in_use = !trimmed.ends_with(';');
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        if trimmed.starts_with("pub use ") {
            in_use = !trimmed.ends_with(';');
            continue;
        }
        return Some(line);
    }
    None
}

/// Collects the Rust sources at `path`: the file itself, or every `.rs` file below a directory.
fn rust_sources(path: &Path) -> Vec<PathBuf> {
    if path.is_file() {
        return vec![path.to_path_buf()];
    }
    if !path.is_dir() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(path).expect("source directory must be readable") {
        let entry_path = entry.expect("directory entry must be readable").path();
        if entry_path.is_dir() {
            found.extend(rust_sources(&entry_path));
        } else if entry_path.extension().is_some_and(|ext| ext == "rs") {
            found.push(entry_path);
        }
    }
    found
}

#[test]
fn platform_owns_process_plumbing() {
    let platform = repo_root().join("crates/olympus-platform/src");
    for file in ["clock.rs", "config.rs", "shutdown.rs", "telemetry/mod.rs"] {
        assert!(
            platform.join(file).is_file(),
            "olympus-platform must own {file}"
        );
    }

    let core = repo_root().join("crates/olympus-core/src");
    for old in ["clock.rs", "config.rs", "shutdown.rs", "telemetry"] {
        for source in rust_sources(&core.join(old)) {
            let text = std::fs::read_to_string(&source)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", source.display()));
            if let Some(line) = first_non_facade_line(&text) {
                panic!(
                    "{} must hold only `pub use` re-exports and comments after the move, found: {line:?}",
                    source.display()
                );
            }
        }
    }
}
