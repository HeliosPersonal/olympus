//! Acceptance tests for the pinned agent image and its calibration lock (AC-03, T3).

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const VERSIONS: &str = "images/agent/cli-versions.json";
const DOCKERFILE: &str = "images/agent/Dockerfile";
const LOCK: &str = "images/agent/calibration-lock.json";
const FIXTURES: &str = "tests/fixtures/agent-clients";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn text(relative: &str) -> String {
    String::from_utf8(read(&root().join(relative))).expect("utf-8")
}

fn collect(base: &Path, relative: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(base.join(relative)).expect("read a fixture directory") {
        let entry = entry.expect("entry");
        let name = format!("{relative}/{}", entry.file_name().to_string_lossy());
        if entry.file_type().expect("type").is_dir() {
            collect(base, &name, out);
        } else {
            out.push(name);
        }
    }
}

/// The calibration inputs relative to the repository root, sorted.
fn inputs(base: &Path) -> Vec<String> {
    let mut paths = vec![VERSIONS.to_owned(), DOCKERFILE.to_owned()];
    collect(base, FIXTURES, &mut paths);
    paths.sort();
    paths
}

/// SHA-256 over each input as path, 0x00, decimal length, 0x00, content.
fn inputs_hash(base: &Path) -> String {
    let mut hasher = Sha256::new();
    for path in inputs(base) {
        let content = read(&base.join(&path));
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(content.len().to_string().as_bytes());
        hasher.update([0]);
        hasher.update(&content);
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn calibration_lock_matches() {
    let lock: serde_json::Value = serde_json::from_str(&text(LOCK)).expect("lock JSON");
    let expected = inputs_hash(&root());
    assert_eq!(
        lock,
        serde_json::json!({ "inputs_sha256": expected }),
        "agent image or fixtures changed: rerun the calibration fixtures and update \
         calibration-lock.json (expected {expected})"
    );
}

#[test]
fn calibration_hash_changes_with_input() {
    let original = inputs_hash(&root());
    for changed in [
        VERSIONS,
        "tests/fixtures/agent-clients/claude/success.jsonl",
    ] {
        let copy = tempfile::tempdir().expect("copy dir");
        for path in inputs(&root()) {
            let target = copy.path().join(&path);
            std::fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
            std::fs::write(&target, read(&root().join(&path))).expect("copy");
        }
        assert_eq!(inputs_hash(copy.path()), original, "the copy hashes alike");
        let target = copy.path().join(changed);
        let mut bytes = read(&target);
        bytes[0] ^= 1;
        std::fs::write(&target, bytes).expect("change one byte");
        assert_ne!(inputs_hash(copy.path()), original, "{changed}");
    }
}

fn is_digest_pinned(line: &str, image: &str) -> bool {
    line.strip_prefix(&format!("FROM {image}@sha256:"))
        .and_then(|rest| rest.split_whitespace().next())
        .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[test]
fn agent_dockerfile_pins_and_disables_updates() {
    let dockerfile = text(DOCKERFILE);
    let lines: Vec<&str> = dockerfile.lines().map(str::trim).collect();
    let from: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| l.starts_with("FROM "))
        .collect();
    assert_eq!(from.len(), 2, "{from:?}");
    assert!(
        is_digest_pinned(from[0], "rust:1.90.0-bookworm"),
        "{}",
        from[0]
    );
    assert!(
        is_digest_pinned(from[1], "node:22-bookworm-slim"),
        "{}",
        from[1]
    );
    for line in [
        "USER 10001",
        "ENV DISABLE_AUTOUPDATER=1",
        "WORKDIR /work",
        "ENTRYPOINT [\"/usr/local/bin/olympus-runner\"]",
    ] {
        assert!(lines.contains(&line), "missing `{line}`");
    }
    assert!(dockerfile.contains("cargo build --release --locked -p olympus-runner"));
    assert!(dockerfile.contains("npm install -g"));
    assert!(dockerfile.contains("cli-versions.json"));
    assert!(!dockerfile.contains("latest"), "no floating version");
}

fn is_exact_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

#[test]
fn cli_versions_are_exact() {
    let versions: serde_json::Value = serde_json::from_str(&text(VERSIONS)).expect("JSON");
    assert_eq!(
        versions["claude_code"]["package"],
        "@anthropic-ai/claude-code"
    );
    let node = versions["node"].as_str().expect("node version");
    assert!(node.starts_with("22.") && is_exact_version(node), "{node}");
    let cli = versions["claude_code"]["version"]
        .as_str()
        .expect("CLI version");
    assert!(is_exact_version(cli), "{cli}");
}

/// The instructions of a Dockerfile, with continued lines joined and comments dropped.
fn instructions(relative: &str) -> Vec<String> {
    let joined = text(relative).replace("\\\n", " ");
    joined
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

#[test]
fn dotnet_dockerfile_repeats_the_agent_stages() {
    let dotnet = instructions("images/agent/dotnet.Dockerfile");
    for line in instructions(DOCKERFILE) {
        // The one line that the .NET image extends.
        if line.starts_with("RUN apt-get update") {
            continue;
        }
        assert!(dotnet.contains(&line), "missing `{line}`");
    }
    let has = |part: &str| dotnet.iter().any(|line| line.contains(part));
    for part in [
        "ca-certificates git",
        "libicu72",
        "libssl3",
        "zlib1g",
        "libstdc++6",
        "mcr.microsoft.com/dotnet/sdk:10.0@sha256:20ea3ff66cb468380b277c332b64cf816a385e44179a11f43fbd9385de4b0f60",
        "/usr/share/dotnet",
        "/usr/bin/dotnet",
        "NUGET_PACKAGES=/work/.nuget/packages",
        "DOTNET_CLI_HOME=/work/.dotnet",
        "DOTNET_ROOT=/usr/share/dotnet",
        "DOTNET_NOLOGO=1",
        "DOTNET_CLI_TELEMETRY_OPTOUT=1",
        "NUGET_CERT_REVOCATION_MODE=offline",
    ] {
        assert!(has(part), "missing `{part}`");
    }
    assert_eq!(
        dotnet
            .iter()
            .filter(|line| line.starts_with("USER "))
            .count(),
        1
    );
}
