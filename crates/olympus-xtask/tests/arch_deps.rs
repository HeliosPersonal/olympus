use olympus_xtask::{
    Dependency, Metadata, Package, apply_baseline, check_dependencies, check_growth, load_baseline,
    load_rules,
};
use std::path::Path;

fn rules() -> olympus_xtask::Rules {
    load_rules(
        r#"[meta]
rules = ["dep-allowlist", "dep-unlisted-crate"]
[crate.domain]
workspace = []
external = ["serde"]
dev_workspace = []
dev_external = ["tokio"]
[crate.facade]
legacy = true
workspace = ["domain"]
dev_workspace = []
"#,
    )
    .unwrap_or_else(|error| panic!("fixture operation failed: {error}"))
}
fn metadata(name: &str, deps: &[(&str, Option<&str>)]) -> Metadata {
    Metadata {
        packages: vec![Package {
            name: name.into(),
            manifest_path: format!("/workspace/crates/{name}/Cargo.toml"),
            dependencies: deps
                .iter()
                .map(|(name, kind)| Dependency {
                    name: (*name).into(),
                    kind: kind.map(str::to_owned),
                })
                .collect(),
        }],
    }
}
fn found(name: &str, deps: &[(&str, Option<&str>)]) -> Vec<olympus_xtask::Violation> {
    check_dependencies(&metadata(name, deps), &rules(), Path::new("/workspace"))
}
fn baseline(entries: &str) -> olympus_xtask::Baseline {
    load_baseline(entries).unwrap_or_else(|error| panic!("fixture operation failed: {error}"))
}
fn entry(count: u32) -> String {
    format!(
        "[[allow]]\nrule = 'dep-allowlist'\npath = 'crates/domain/Cargo.toml'\ndetail = 'sqlx/normal'\ncount = {count}\n"
    )
}
#[test]
fn good_workspace_has_no_violations() {
    assert!(found("domain", &[("serde", None), ("tokio", Some("dev"))]).is_empty());
}
#[test]
fn forbidden_sqlx_in_domain_is_reported() {
    let v = found("domain", &[("sqlx", None)]);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].rule, "dep-allowlist");
    assert_eq!(v[0].detail, "sqlx/normal");
    assert_eq!(v[0].path, "crates/domain/Cargo.toml");
    assert_eq!(v[0].line, 1);
}
#[test]
fn dev_and_build_use_their_respective_allowlists() {
    assert_eq!(
        found(
            "domain",
            &[("serde", Some("dev")), ("tokio", Some("build"))]
        )
        .len(),
        2
    );
    assert!(found("domain", &[("serde", Some("build"))]).is_empty());
}
#[test]
fn legacy_external_dependency_is_reported() {
    assert_eq!(found("facade", &[("serde", None)]).len(), 1);
}
#[test]
fn crate_without_rules_is_reported() {
    assert_eq!(found("unknown", &[])[0].rule, "dep-unlisted-crate");
}
#[test]
fn repeated_declarations_count_individually() {
    assert_eq!(found("domain", &[("sqlx", None), ("sqlx", None)]).len(), 2);
}
#[test]
fn baseline_suppresses_up_to_count_and_reports_stale() {
    let violations = found("domain", &[("sqlx", None), ("sqlx", None)]);
    assert_eq!(
        apply_baseline(
            found("domain", &[("sqlx", None), ("sqlx", None)]),
            &baseline(&entry(1))
        )
        .len(),
        1
    );
    assert!(
        apply_baseline(
            found("domain", &[("sqlx", None), ("sqlx", None)]),
            &baseline(&entry(2))
        )
        .is_empty()
    );
    let stale = apply_baseline(violations, &baseline(&entry(3)));
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].rule, "baseline-stale");
    assert_eq!(stale[0].path, "tools/arch/baseline.toml");
}
#[test]
fn malformed_baseline_entries_are_rejected() {
    for text in [
        "[[allow]]\nrule='x'\npath='p'\n",
        "[[allow]]\nrule='x'\npath='p'\ncount=1\nlimit=1\n",
        &format!("{}{}", entry(1), entry(1)),
    ] {
        assert!(load_baseline(text).is_err());
    }
}
#[test]
fn growth_compares_existing_entries_and_active_rules() {
    let empty = baseline("");
    let one = baseline(&entry(1));
    let two = baseline(&entry(2));
    assert!(check_growth(&empty, &[], &one).is_empty());
    assert_eq!(
        check_growth(&empty, &["dep-allowlist".into()], &one).len(),
        1
    );
    assert_eq!(check_growth(&one, &[], &two).len(), 1);
    assert!(check_growth(&two, &[], &one).is_empty());
}

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "olympus-arch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("crates/domain/src"))
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::create_dir_all(root.join("crates/dep/src"))
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers=['crates/domain','crates/dep']\nresolver='2'\n",
        )
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::write(
            root.join("crates/dep/Cargo.toml"),
            "[package]\nname='dep'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::write(root.join("crates/dep/src/lib.rs"), "")
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::write(
            root.join("crates/domain/Cargo.toml"),
            "[package]\nname='domain'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::write(root.join("crates/domain/src/lib.rs"), "")
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        Self(root)
    }
    fn write(&self, path: &str, content: &str) {
        let p = self.0.join(path);
        fs::create_dir_all(
            p.parent()
                .unwrap_or_else(|| panic!("fixture path has no parent")),
        )
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::write(p, content).unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    }
    fn arch(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("arch")
            .arg("--root")
            .arg(&self.0)
            .args(args)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}"))
    }
    fn git(&self, args: &[&str]) {
        let result = Command::new("git")
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    fn commit(&self) {
        self.git(&["add", "."]);
        self.git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "fixture",
        ]);
    }
    fn rules(&self) {
        self.write("tools/arch/rules.toml", "[meta]\nrules=['dep-allowlist','dep-unlisted-crate']\n[crate.domain]\nworkspace=[]\nexternal=[]\ndev_workspace=[]\ndev_external=[]\n[crate.dep]\nworkspace=[]\nexternal=[]\ndev_workspace=[]\ndev_external=[]\n");
    }
    fn forbidden(&self) {
        self.write("crates/domain/Cargo.toml", "[package]\nname='domain'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nalias={package='dep',path='../dep',optional=true}\n[target.'cfg(windows)'.dependencies]\ndep={path='../dep'}\n");
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
fn fixture_entry(count: u32) -> String {
    format!(
        "[[allow]]\nrule='dep-allowlist'\npath='crates/domain/Cargo.toml'\ndetail='dep/normal'\ncount={count}\n"
    )
}
#[test]
fn renamed_optional_and_target_specific_declarations_are_counted() {
    let f = Fixture::new();
    f.rules();
    f.forbidden();
    let out = f.arch(&["--init-baseline"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let b = load_baseline(
        &fs::read_to_string(f.0.join("tools/arch/baseline.toml"))
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}")),
    )
    .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    let e = b
        .allow
        .iter()
        .find(|e| e.detail == "dep/normal")
        .unwrap_or_else(|| panic!("baseline missing dependency entry"));
    assert_eq!(e.count, Some(2));
}
#[test]
fn init_refuses_to_overwrite_and_shrink_refuses_growth() {
    let f = Fixture::new();
    f.rules();
    f.forbidden();
    f.write("tools/arch/baseline.toml", "");
    assert_eq!(f.arch(&["--init-baseline"]).status.code(), Some(2));
    assert_eq!(f.arch(&["--shrink-baseline"]).status.code(), Some(1));
    assert_eq!(
        fs::read_to_string(f.0.join("tools/arch/baseline.toml"))
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}")),
        ""
    );
}
#[test]
fn shrink_preserves_limit_entries() {
    let f = Fixture::new();
    f.rules();
    f.write(
        "tools/arch/baseline.toml",
        "[[allow]]\nrule='future-size'\npath='x'\nlimit=10\n",
    );
    let out = f.arch(&["--shrink-baseline"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let b = load_baseline(
        &fs::read_to_string(f.0.join("tools/arch/baseline.toml"))
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}")),
    )
    .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    assert_eq!(b.allow[0].limit, Some(10));
}
#[test]
fn absent_files_are_empty_and_malformed_files_exit_two() {
    let f = Fixture::new();
    assert!(f.arch(&[]).status.success());
    f.write("tools/arch/rules.toml", "[");
    assert_eq!(f.arch(&[]).status.code(), Some(2));
    f.rules();
    f.write("tools/arch/baseline.toml", "[");
    assert_eq!(f.arch(&[]).status.code(), Some(2));
    f.write(
        "tools/arch/baseline.toml",
        &format!("{}{}", fixture_entry(1), fixture_entry(1)),
    );
    assert_eq!(f.arch(&[]).status.code(), Some(2));
}
#[test]
fn unresolvable_ref_exits_2() {
    let f = Fixture::new();
    f.git(&["init", "-q"]);
    f.commit();
    let o = f.arch(&["--against", "no-such-ref"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("cannot resolve no-such-ref"));
}
#[test]
fn historical_missing_files_and_growth_are_independent() {
    let f = Fixture::new();
    f.git(&["init", "-q"]);
    f.commit();
    f.rules();
    f.forbidden();
    f.write("tools/arch/baseline.toml", &fixture_entry(2));
    assert!(f.arch(&["--against", "HEAD"]).status.success());
    f.git(&["add", "tools/arch/rules.toml"]);
    f.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "-qm",
        "rules",
    ]);
    let o = f.arch(&["--against", "HEAD"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("baseline-grown"));
}
#[test]
fn historical_baseline_compared_when_rules_missing() {
    let f = Fixture::new();
    f.git(&["init", "-q"]);
    f.write("tools/arch/baseline.toml", &fixture_entry(1));
    f.commit();
    f.rules();
    f.forbidden();
    f.write("tools/arch/baseline.toml", &fixture_entry(2));
    let o = f.arch(&["--against", "HEAD"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("baseline-grown"));
}
#[test]
fn real_workspace_matches_baseline_offline_under_five_seconds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let start = Instant::now();
    let o = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["arch", "--root"])
        .arg(root)
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(start.elapsed().as_secs_f64() < 5.0);
}
#[test]
fn legacy_may_depend_on_listed_workspace_crate() {
    let mut m = metadata("facade", &[("domain", None)]);
    m.packages.push(metadata("domain", &[]).packages.remove(0));
    assert!(check_dependencies(&m, &rules(), Path::new("/workspace")).is_empty());
}

#[test]
fn zero_count_entry_without_matching_violations_is_stale() {
    let violations = apply_baseline(Vec::new(), &baseline(&entry(0)));
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].rule, "baseline-stale");
    assert_eq!(violations[0].path, "tools/arch/baseline.toml");
    assert_eq!(violations[0].line, 1);
}

#[cfg(unix)]
#[test]
fn check_fast_prints_architecture_diagnostics() {
    let f = Fixture::new();
    let shim = f.0.join("cargo");
    // The real baseline now holds only size entries, so the shim forces a dependency violation
    // that no baseline entry covers: olympus-domain must not depend on tokio.
    const SHIM_METADATA: &str = r#"{"packages":[{"name":"olympus-domain","manifest_path":"crates/olympus-domain/Cargo.toml","dependencies":[{"name":"tokio","kind":null}]}]}"#;
    write_executable(
        &shim,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = metadata ]; then printf '%s\\n' '{SHIM_METADATA}'; fi\nexit 0\n"
        ),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["check", "--fast"])
        .env("PATH", &f.0)
        .output()
        .unwrap_or_else(|error| panic!("run check: {error}"));
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("step arch: FAILED"));
    assert!(
        stderr(&output).contains("dep-allowlist"),
        "{}",
        stderr(&output)
    );
}

/// Writes `text` to `path` with mode 755 through a child process, so that no process which a
/// parallel test starts inherits a write descriptor and makes the exec fail with ETXTBSY.
/// `olympus_testkit::executable` does the same; this crate may not depend on the testkit.
#[cfg(unix)]
fn write_executable(path: &Path, text: &str) {
    use std::io::Write;
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("start the writer: {error}"));
    writer
        .stdin
        .take()
        .unwrap_or_else(|| panic!("stdin is piped"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("send the executable: {error}"));
    let status = writer
        .wait()
        .unwrap_or_else(|error| panic!("wait for the writer: {error}"));
    assert!(
        status.success(),
        "writing {} failed: {status}",
        path.display()
    );
}
