use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root must exist")
}
fn command() -> String {
    let settings: Value = serde_json::from_str(
        &fs::read_to_string(root().join(".claude/settings.json")).expect("settings"),
    )
    .expect("valid JSON");
    settings["hooks"]["PostToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .expect("command")
        .to_owned()
}
fn run(command: &str, file: &str) -> std::process::Output {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("shell");
    write!(
        child.stdin.take().expect("child stdin must be piped"),
        "{{\"tool_input\":{{\"file_path\":\"{file}\"}}}}"
    )
    .expect("hook input must be written");
    child.wait_with_output().expect("hook process must finish")
}
#[test]
fn hook_json_has_the_post_tool_use_entry() {
    let text = fs::read_to_string(root().join(".claude/settings.json")).expect("settings");
    let v: Value = serde_json::from_str(&text).expect("valid JSON");
    let entry = &v["hooks"]["PostToolUse"][0];
    assert_eq!(entry["matcher"], "Edit|Write|MultiEdit");
    assert_eq!(entry["hooks"][0]["type"], "command");
    assert_eq!(
        entry["hooks"][0]["command"],
        "f=$(jq -r '.tool_input.file_path // empty' 2>/dev/null); case \"$f\" in *.rs|*/Cargo.toml) cargo xtask arch --quiet >&2 || exit 2;; esac; exit 0"
    );
}
#[test]
fn hook_ignores_markdown_edits() {
    let o = run(&command(), "README.md");
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    assert!(o.stderr.is_empty());
}
#[test]
fn hook_reports_rust_edit_violations_on_stderr() {
    let c = command().replace(
        "cargo xtask arch --quiet",
        "sh -c 'echo \"src-x crates/a.rs:1 m\"; exit 1'",
    );
    let o = run(&c, "crates/a.rs");
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("src-x crates/a.rs:1 m"));
    assert!(o.stdout.is_empty());
}
#[test]
fn hook_is_silent_for_a_clean_rust_edit() {
    let c = command().replace("cargo xtask arch --quiet", "true");
    let o = run(&c, "crates/a.rs");
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    assert!(o.stderr.is_empty());
}
