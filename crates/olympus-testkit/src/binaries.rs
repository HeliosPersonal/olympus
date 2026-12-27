//! The executables that process tests start. A path from the environment wins; otherwise the
//! test builds the executable itself, so a plain `cargo test --workspace` needs no setup.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[allow(clippy::disallowed_methods)]
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn cargo_build(args: &[&str], target_dir: Option<&Path>) {
    let cargo = env_path("CARGO").unwrap_or_else(|| PathBuf::from("cargo"));
    let mut command = Command::new(cargo);
    command
        .current_dir(workspace_root())
        .args(["build", "--locked", "--quiet"])
        .args(args);
    if let Some(dir) = target_dir {
        command.env("CARGO_TARGET_DIR", dir);
    }
    let status = command.status().expect("start cargo");
    assert!(status.success(), "cargo build {args:?} failed");
}

fn orchestrator(variable: &str, directory: &str, feature: &[&str]) -> PathBuf {
    if let Some(path) = env_path(variable) {
        assert!(
            path.is_absolute() && path.is_file(),
            "{variable} must name an existing executable by its absolute path"
        );
        return path;
    }
    // Separate target directories keep feature unification away from the production artifact.
    let target = workspace_root().join("target").join(directory);
    let mut args = vec![
        "-p",
        "olympus-orchestrator",
        "--bin",
        "olympus-orchestrator",
    ];
    args.extend_from_slice(feature);
    cargo_build(&args, Some(&target));
    target.join("debug/olympus-orchestrator")
}

/// The feature-free orchestrator.
pub fn production_orchestrator() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| orchestrator("OLYMPUS_T14_PRODUCTION_BIN", "t14-production", &[]))
        .clone()
}

/// The orchestrator that may dispatch to the fake cluster.
pub fn fixture_orchestrator() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        orchestrator(
            "OLYMPUS_T14_FIXTURE_BIN",
            "t14-fixture",
            &["--features", "delivery-fixture-dispatch"],
        )
    })
    .clone()
}

/// `olympus-api` or `olympus-admin` beside the running test executable.
pub fn api_binary(name: &str) -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    let directory = BUILT.get_or_init(|| {
        let test = std::env::current_exe().expect("the test executable");
        // <target>/<profile>/deps/<test>
        let profile = test
            .parent()
            .and_then(Path::parent)
            .expect("a target directory")
            .to_path_buf();
        let target = profile.parent().expect("a target directory").to_path_buf();
        // A stale executable would test old code, so cargo decides whether to rebuild.
        cargo_build(&["-p", "olympus-api", "--bins"], Some(&target));
        profile
    });
    directory.join(name)
}
