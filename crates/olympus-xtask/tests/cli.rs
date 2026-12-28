use std::{path::Path, process::Command, time::Instant};

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("failed to run xtask: {error}"))
}
fn out(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
#[test]
fn alias_runs_the_xtask_binary() {
    let config = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.cargo/config.toml"),
    )
    .unwrap_or_else(|error| panic!("failed to read alias config: {error}"));
    assert!(config.contains("xtask = \"run --quiet --package olympus-xtask --\""));
}
#[test]
fn help_lists_check_and_arch() {
    let o = run(&["help"]);
    assert!(o.status.success());
    assert!(out(&o).contains("check") && out(&o).contains("arch"));
}
#[test]
fn no_arguments_prints_usage_and_exits_0() {
    assert!(run(&[]).status.success());
}
#[test]
fn unknown_subcommand_exits_2() {
    assert_eq!(run(&["wat"]).status.code(), Some(2));
}
#[test]
fn arch_with_workspace_baseline_exits_0() {
    let o = run(&["arch"]);
    assert!(o.status.success());
    assert!(out(&o).contains("0 violations"));
}
#[test]
fn arch_quiet_prints_nothing_without_violations() {
    assert!(out(&run(&["arch", "--quiet"])).is_empty());
}
#[test]
fn arch_missing_root_exits_2() {
    assert_eq!(
        run(&["arch", "--root", "/nonexistent"]).status.code(),
        Some(2)
    );
}
#[test]
fn arch_finishes_within_twenty_seconds() {
    let t = Instant::now();
    assert!(run(&["arch"]).status.success());
    // About 2 s on a developer machine; a loaded CI runner took 5.3 s.
    assert!(t.elapsed().as_secs_f64() < 20.0);
}

#[test]
fn arch_quiet_prints_only_violation_lines() {
    let root = std::env::temp_dir().join(format!("xtask-arch-quiet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("tools/arch")).unwrap();
    std::fs::create_dir_all(root.join("crates/olympus-domain/src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/olympus-domain\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/olympus-domain/Cargo.toml"),
        "[package]\nname = \"olympus-domain\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("tools/arch/rules.toml"),
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/arch/rules.toml"))
            .unwrap(),
    )
    .unwrap();
    std::fs::write(root.join("tools/arch/baseline.toml"), "").unwrap();
    std::fs::write(
        root.join("crates/olympus-domain/src/lib.rs"),
        "fn f() { let _ = std::time::SystemTime::now(); }\n",
    )
    .unwrap();
    let o = run(&["arch", "--quiet", "--root", root.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        o.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(out(&o).is_empty(), "quiet mode must suppress summary");
    assert!(
        String::from_utf8_lossy(&o.stderr)
            .contains("src-wall-clock crates/olympus-domain/src/lib.rs")
    );
}
