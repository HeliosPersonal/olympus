use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

trait FixtureResult<T> {
    fn fixture(self) -> T;
}
impl<T, E: std::fmt::Debug> FixtureResult<T> for Result<T, E> {
    fn fixture(self) -> T {
        self.unwrap_or_else(|error| panic!("fixture operation failed: {error:?}"))
    }
}
impl<T> FixtureResult<T> for Option<T> {
    fn fixture(self) -> T {
        self.unwrap_or_else(|| panic!("fixture value missing"))
    }
}

static NEXT: AtomicUsize = AtomicUsize::new(0);
const OLD: &str = "crates/domain/src/old.rs";
const NEW: &str = "crates/domain/src/new.rs";
const ITEM: &str = "pub fn run() { tokio::spawn(task); }\n";

struct Fixture {
    root: PathBuf,
    base: String,
}
impl Fixture {
    fn write(&self, path: &str, data: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().fixture()).fixture();
        fs::write(path, data).fixture();
    }
    fn git(&self, args: &[&str]) -> String {
        let o = Command::new("git")
            .current_dir(&self.root)
            .args(args)
            .output()
            .fixture();
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).fixture().trim().into()
    }
    fn regenerate_lock(&self) {
        let o = Command::new("cargo")
            .current_dir(&self.root)
            .args(["generate-lockfile", "--offline"])
            .output()
            .fixture();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    fn commit(&self) {
        self.git(&["add", "-A"]);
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
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "olympus-relocation-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).fixture();
        let mut f = Self {
            root,
            base: String::new(),
        };
        f.git(&["init", "-q"]);
        f.write(
            "Cargo.toml",
            &fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml")).fixture().replace(r#"members = ["crates/olympus-domain", "crates/olympus-core", "crates/olympus-api", "crates/olympus-orchestrator", "crates/olympus-xtask"]"#, r#"members = ["crates/domain", "crates/other", "crates/olympus-xtask"]"#),
        );
        f.write(
            "crates/domain/Cargo.toml",
            "[package]\nname='domain'\nversion='0.1.0'\nedition='2021'\n",
        );
        f.write(
            "crates/other/Cargo.toml",
            "[package]\nname='other'\nversion='0.1.0'\nedition='2021'\n",
        );
        f.write("crates/other/src/lib.rs", "");
        f.write("crates/domain/src/lib.rs", "mod old;\nmod new;\n");
        f.write(OLD, ITEM);
        f.write(NEW, "");
        f.write(
            "tools/arch/rules.toml",
            "[meta]\nrules=['src-detached-spawn']\n[crate.domain]\n[source.src-detached-spawn]\n",
        );
        f.write("tools/arch/baseline.toml", &entry(OLD));
        let src = Path::new(env!("CARGO_MANIFEST_DIR"));
        copy_tree(&src.join("src"), &f.root.join("crates/olympus-xtask/src"));
        for path in [
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".cargo/config.toml",
        ] {
            let source = src.join("../..").join(path);
            if source.is_file() && path != "Cargo.toml" {
                let dest = f.root.join(path);
                fs::create_dir_all(dest.parent().fixture()).fixture();
                fs::copy(source, dest).fixture();
            }
        }
        fs::copy(
            src.join("Cargo.toml"),
            f.root.join("crates/olympus-xtask/Cargo.toml"),
        )
        .fixture();
        let lock = Command::new("cargo")
            .current_dir(&f.root)
            .args(["generate-lockfile", "--offline"])
            .output()
            .fixture();
        assert!(
            lock.status.success(),
            "{}",
            String::from_utf8_lossy(&lock.stderr)
        );
        f.commit();
        f.base = f.git(&["rev-parse", "HEAD"]);
        f.git(&["update-ref", "refs/remotes/origin/main", &f.base]);
        f
    }
    fn moved(&self) {
        self.assert_scanned(OLD);
        self.write(OLD, "");
        self.write(NEW, ITEM);
        self.write("tools/arch/baseline.toml", &entry(NEW));
        self.assert_scanned(NEW);
    }
    fn assert_scanned(&self, path: &str) {
        let rules = olympus_xtask::load_rules(
            &fs::read_to_string(self.root.join("tools/arch/rules.toml")).fixture(),
        )
        .fixture();
        let found = olympus_xtask::scan_sources(&self.root, &rules);
        assert_eq!(
            found
                .iter()
                .filter(|v| v.rule == "src-detached-spawn" && v.path == path && v.detail.is_empty())
                .count(),
            1,
            "missing actual scanner finding at {path}"
        );
    }
    fn witness(&self) -> String {
        let start = ITEM.find("tokio::spawn").fixture();
        let end = start + "tokio::spawn".len();
        format!(
            "version = 1\nbase = '{}'\n[[move]]\nrule = 'src-detached-spawn'\ndetail = ''\nold_path = '{OLD}'\nnew_path = '{NEW}'\nold_start = {start}\nold_end = {end}\nnew_start = {start}\nnew_end = {end}\n",
            self.base
        )
    }
    fn arch(&self, base: &str) -> Output {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        Command::new("cargo")
            .current_dir(&self.root)
            .env("CARGO_TARGET_DIR", target)
            .args(["xtask", "arch", "--root"])
            .arg(&self.root)
            .args(["--against", base])
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .fixture()
    }
}
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).fixture();
    for e in fs::read_dir(from).fixture() {
        let e = e.fixture();
        if e.path().is_dir() {
            copy_tree(&e.path(), &to.join(e.file_name()));
        } else {
            fs::copy(e.path(), to.join(e.file_name())).fixture();
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn entry(path: &str) -> String {
    format!("[[allow]]\nrule='src-detached-spawn'\npath='{path}'\ndetail=''\ncount=1\n")
}
fn report(o: &Output) -> String {
    format!(
        "status: {}\nstdout: {}\nstderr: {}",
        o.status,
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}
#[test]
fn unique_move_passes() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    let o = f.arch(&f.base);
    assert!(o.status.success(), "{}", report(&o));
}
#[test]
fn missing_witness_fails() {
    let f = Fixture::new();
    f.moved();
    f.commit();
    let o = f.arch(&f.base);
    assert!(
        !o.status.success() && report(&o).contains("baseline-grown"),
        "{}",
        report(&o)
    );
}
#[test]
fn ci_against_automatically_applies_committed_manifest() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    let o = f.arch("origin/main");
    assert!(o.status.success(), "{}", report(&o));
}
#[test]
fn unchanged_baseline_passes() {
    let f = Fixture::new();
    let o = f.arch(&f.base);
    assert!(o.status.success(), "{}", report(&o));
}

fn assert_rejected(f: &Fixture, expected: &str) {
    let o = f.arch(&f.base);
    let output = report(&o);
    assert!(!o.status.success(), "{output}");
    assert!(output.to_lowercase().contains(expected), "{output}");
}
#[test]
fn malformed_witness_fails() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", "version = [");
    f.commit();
    assert_rejected(&f, "manifest");
}
#[test]
fn wrong_base_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(
        "tools/arch/relocations.toml",
        &f.witness().replace(&f.base, &"0".repeat(40)),
    );
    f.commit();
    assert_rejected(&f, "base ");
}
#[test]
fn dirty_tree_fails() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    f.write(OLD, "// dirty\n");
    assert_rejected(&f, "dirty");
}
#[test]
fn modified_uncommitted_manifest_fails() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    f.write("tools/arch/relocations.toml", "version = 1\n");
    assert_rejected(&f, "dirty");
}
#[test]
fn invalid_span_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(
        "tools/arch/relocations.toml",
        &f.witness().replace("old_start = 15", "old_start = 99999"),
    );
    f.commit();
    assert_rejected(&f, "span");
}
#[test]
fn duplicate_reuse_fails() {
    let f = Fixture::new();
    f.moved();
    let w = f.witness();
    let table = w.split_once("[[move]]").fixture().1;
    f.write(
        "tools/arch/relocations.toml",
        &format!("{w}[[move]]{table}"),
    );
    f.commit();
    assert_rejected(&f, "duplicate");
}
#[test]
fn modified_item_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(NEW, "pub fn run() { tokio::spawn(other); }\n");
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "item");
}
#[test]
fn scanner_or_rules_change_fails() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.write("crates/olympus-xtask/src/extra.rs", "// changed scanner\n");
    f.commit();
    assert_rejected(&f, "scanner");
}
#[test]
fn package_manifest_change_fails() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.write(
        "crates/domain/Cargo.toml",
        "[package]\nname='domain'\nversion='0.1.0'\nedition='2021'\ndescription='changed'\n",
    );
    f.commit();
    assert_rejected(&f, "package");
}
#[test]
fn missing_commit_fails() {
    let f = Fixture::new();
    let o = f.arch(&"0".repeat(40));
    assert!(
        !o.status.success() && report(&o).contains("cannot resolve"),
        "{}",
        report(&o)
    );
}
#[test]
fn ordinary_without_manifest_unchanged() {
    let f = Fixture::new();
    let o = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(&f.root)
        .args(["arch", "--root"])
        .arg(&f.root)
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .fixture();
    assert!(o.status.success(), "{}", report(&o));
}

#[test]
fn new_code_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(
        NEW,
        &format!("{ITEM}fn extra() {{ tokio::spawn(task); }}\n"),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "src-detached-spawn");
}
#[test]
fn rule_or_detail_change_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(
        "tools/arch/relocations.toml",
        &f.witness().replace("detail = ''", "detail = 'different'"),
    );
    f.commit();
    assert_rejected(&f, "detail");
}
#[test]
fn missing_historical_finding_fails() {
    let mut f = Fixture::new();
    f.write(OLD, "pub fn safe() {}\n");
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    f.write(OLD, "");
    f.write(NEW, ITEM);
    f.write("tools/arch/baseline.toml", &entry(NEW));
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "historical");
}
#[test]
fn unsupported_item_fails() {
    let mut f = Fixture::new();
    let nested = format!("mod inner {{ {ITEM}}}\n");
    f.write(OLD, &nested);
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    let start = nested.find("tokio::spawn").fixture();
    let end = start + "tokio::spawn".len();
    f.write(OLD, "");
    f.write(NEW, &nested);
    f.write("tools/arch/baseline.toml", &entry(NEW));
    let witness = format!(
        "version = 1\nbase = '{}'\n[[move]]\nrule = 'src-detached-spawn'\ndetail = ''\nold_path = '{OLD}'\nnew_path = '{NEW}'\nold_start = {start}\nold_end = {end}\nnew_start = {start}\nnew_end = {end}\n",
        f.base
    );
    f.write("tools/arch/relocations.toml", &witness);
    f.commit();
    assert_rejected(&f, "unsupported");
}
#[test]
fn ordinary_growth_still_fails() {
    let f = Fixture::new();
    f.moved();
    f.commit();
    assert_rejected(&f, "baseline-grown");
}
#[test]
fn stale_baseline_still_fails() {
    let f = Fixture::new();
    f.write(OLD, "");
    f.commit();
    assert_rejected(&f, "baseline-stale");
}
#[test]
fn unmatched_growth_with_witness_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(
        NEW,
        &format!("{ITEM}fn extra() {{ tokio::spawn(task); }}\n"),
    );
    f.write(
        "tools/arch/baseline.toml",
        &entry(NEW).replace("count=1", "count=2"),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "growth");
}
#[test]
fn overall_growth_fails() {
    let f = Fixture::new();
    f.write(NEW, ITEM);
    f.write(
        "tools/arch/baseline.toml",
        &format!("{}{}", entry(OLD), entry(NEW)),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "growth");
}
#[test]
fn per_rule_growth_fails() {
    let mut f = Fixture::new();
    let env_path = "crates/domain/src/env.rs";
    f.write("crates/domain/src/lib.rs", "mod old;\nmod new;\nmod env;\n");
    f.write(env_path, "fn env() { std::env::var(\"x\"); }\n");
    f.write("tools/arch/rules.toml", "[meta]\nrules=['src-detached-spawn','src-env-read']\n[crate.domain]\n[source.src-detached-spawn]\n[source.src-env-read]\n");
    let env_entry = entry(env_path).replace("src-detached-spawn", "src-env-read");
    f.write(
        "tools/arch/baseline.toml",
        &format!("{}{}", entry(OLD), env_entry),
    );
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    f.moved();
    f.write(env_path, "");
    f.write(
        NEW,
        &format!("{ITEM}fn extra() {{ tokio::spawn(task); }}\n"),
    );
    f.write(
        "tools/arch/baseline.toml",
        &entry(NEW).replace("count=1", "count=2"),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "per-rule");
}
#[test]
fn toolchain_inputs_changed_fail() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    let toolchain = fs::read_to_string(f.root.join("rust-toolchain.toml")).fixture();
    f.write("rust-toolchain.toml", &format!("{toolchain}\n# changed\n"));
    f.commit();
    assert_rejected(&f, "toolchain");
}
#[test]
fn feature_or_cargo_config_change_fails() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.write(
        ".cargo/config.toml",
        "[alias]\nxtask = 'run --package olympus-xtask --'\n[net]\noffline = true\n",
    );
    f.commit();
    assert_rejected(&f, "config");
}
#[test]
fn unresolvable_or_ambiguous_module_fails() {
    let f = Fixture::new();
    f.moved();
    f.write("crates/domain/src/lib.rs", "mod old;\n");
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "module");
}
#[test]
fn conditional_module_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(
        "crates/domain/src/lib.rs",
        "mod old;\n#[cfg(unix)] mod new;\n",
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "module");
}
#[test]
fn non_utf8_source_fails() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    fs::write(f.root.join(NEW), b"\xff").fixture();
    f.commit();
    assert_rejected(&f, "utf");
}
#[test]
fn overlapping_spans_fail() {
    let f = Fixture::new();
    f.moved();
    let w = f.witness();
    let table = w
        .split_once("[[move]]")
        .fixture()
        .1
        .replace("old_start = 15", "old_start = 16");
    f.write(
        "tools/arch/relocations.toml",
        &format!("{w}[[move]]{table}"),
    );
    f.commit();
    assert_rejected(&f, "overlap");
}
#[test]
fn unresolvable_item_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(NEW, "pub fn run( { tokio::spawn(task); }\n");
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "parse");
}

#[test]
fn cross_module_function_same_crate_passes() {
    let f = Fixture::new();
    f.moved();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    let o = f.arch(&f.base);
    assert!(o.status.success(), "{}", report(&o));
}
#[test]
fn deleted_manifest_gives_no_credit() {
    let mut f = Fixture::new();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    f.moved();
    fs::remove_file(f.root.join("tools/arch/relocations.toml")).fixture();
    f.commit();
    assert_rejected(&f, "baseline-grown");
}
#[test]
fn unchanged_base_manifest_is_inert() {
    let mut f = Fixture::new();
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    f.moved();
    f.commit();
    assert_rejected(&f, "baseline-grown");
}
#[test]
fn duplicate_candidates_fail() {
    let f = Fixture::new();
    f.moved();
    f.write(OLD, ITEM);
    f.write(
        "tools/arch/baseline.toml",
        &format!("{}{}", entry(OLD), entry(NEW)),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "duplicate");
}
#[test]
fn cross_crate_move_fails() {
    let f = Fixture::new();
    f.moved();
    let p = "crates/other/src/lib.rs";
    f.write(
        "crates/other/Cargo.toml",
        "[package]\nname='other'\nversion='0.1.0'\nedition='2021'\n",
    );
    f.write(p, ITEM);
    f.write(NEW, "");
    f.write("tools/arch/baseline.toml", &entry(p));
    f.write("tools/arch/relocations.toml", &f.witness().replace(NEW, p));
    f.commit();
    assert_rejected(&f, "cross-crate");
}

#[test]
fn physical_path_change_same_module_passes() {
    let mut f = Fixture::new();
    f.write("crates/domain/src/lib.rs", "mod old;\n");
    fs::remove_file(f.root.join(NEW)).fixture();
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    let dest = "crates/domain/src/old/mod.rs";
    fs::remove_file(f.root.join(OLD)).fixture();
    f.write(dest, ITEM);
    f.write("tools/arch/baseline.toml", &entry(dest));
    f.write(
        "tools/arch/relocations.toml",
        &f.witness().replace(NEW, dest),
    );
    f.commit();
    let o = f.arch(&f.base);
    assert!(o.status.success(), "{}", report(&o));
}
fn variant_move(enum_a: &str, enum_b: &str) {
    let mut f = Fixture::new();
    f.write(
        "crates/domain/Cargo.toml",
        "[package]\nname='olympus-core'\nversion='0.1.0'\nedition='2021'\n",
    );
    f.regenerate_lock();
    let attr = "#[allow(dead_code)]";
    let old = format!("enum {enum_a} {{ {attr} Bad, }}\n");
    let new = format!("enum {enum_b} {{ {attr} Bad, }}\n");
    let baseline = |path| {
        format!(
            "{}{}",
            entry(path),
            entry("crates/olympus-xtask/src/main.rs").replace("count=1", "count=2")
        )
        .replace("src-detached-spawn", "src-lint-escape")
    };
    f.write(
        "tools/arch/rules.toml",
        "[meta]\nrules=['src-lint-escape']\n[crate.olympus-core]\n[source.src-lint-escape]\n",
    );
    f.write(OLD, &old);
    let rules = olympus_xtask::load_rules(
        &fs::read_to_string(f.root.join("tools/arch/rules.toml")).fixture(),
    )
    .fixture();
    assert_eq!(
        olympus_xtask::scan_sources(&f.root, &rules)
            .iter()
            .filter(|v| v.rule == "src-lint-escape" && v.path == OLD)
            .count(),
        1
    );
    f.write("tools/arch/baseline.toml", &baseline(OLD));
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    let os = old.find(attr).fixture();
    let ns = new.find(attr).fixture();
    f.write(OLD, &format!("enum {enum_a} {{}}\n"));
    f.write(NEW, &new);
    assert_eq!(
        olympus_xtask::scan_sources(&f.root, &rules)
            .iter()
            .filter(|v| v.rule == "src-lint-escape" && v.path == NEW)
            .count(),
        1
    );
    f.write("tools/arch/baseline.toml", &baseline(NEW));
    let witness = format!(
        "version = 1\nbase = '{}'\n[[move]]\nrule = 'src-lint-escape'\ndetail = ''\nold_path = '{OLD}'\nnew_path = '{NEW}'\nold_start = {os}\nold_end = {}\nnew_start = {ns}\nnew_end = {}\n",
        f.base,
        os + attr.len(),
        ns + attr.len()
    );
    f.write("tools/arch/relocations.toml", &witness);
    f.commit();
    let o = f.arch(&f.base);
    assert!(o.status.success(), "{}", report(&o));
}
#[test]
fn cross_module_enum_variant_same_crate_passes() {
    variant_move("Old", "New");
}

fn limit_fixture() -> Fixture {
    let mut f = Fixture::new();
    f.write("tools/arch/rules.toml", "[meta]\nrules=['src-detached-spawn','src-file-size']\n[crate.domain]\n[source.src-detached-spawn]\n[source.src-file-size]\nmax_lines=400\n");
    f.write("crates/domain/src/large.rs", &"fn large() {}\n".repeat(410));
    f.write("tools/arch/baseline.toml", &format!("{}[[allow]]\nrule='src-file-size'\npath='crates/domain/src/large.rs'\ndetail=''\nlimit=410\n", entry(OLD)));
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    f
}
fn size_entry(field: &str) -> String {
    format!(
        "[[allow]]\nrule='src-file-size'\npath='crates/domain/src/large.rs'\ndetail=''\n{field}\n"
    )
}
#[test]
fn limit_growth_fails() {
    let f = limit_fixture();
    f.moved();
    f.write("crates/domain/src/large.rs", &"fn large() {}\n".repeat(411));
    f.write(
        "tools/arch/baseline.toml",
        &format!("{}{}", entry(NEW), size_entry("limit=411")),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "baseline-grown");
}
#[test]
fn limit_to_count_fails() {
    let f = limit_fixture();
    f.moved();
    f.write(
        "tools/arch/baseline.toml",
        &format!("{}{}", entry(NEW), size_entry("count=1")),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "baseline-grown");
}
#[test]
fn count_to_limit_fails() {
    let f = Fixture::new();
    f.moved();
    f.write(
        "tools/arch/baseline.toml",
        &format!("{}{}", entry(NEW), entry(OLD).replace("count=1", "limit=1")),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "baseline-grown");
}
#[test]
fn new_limit_key_fails() {
    let mut f = Fixture::new();
    f.write("tools/arch/rules.toml", "[meta]\nrules=['src-detached-spawn','src-file-size']\n[crate.domain]\n[source.src-detached-spawn]\n[source.src-file-size]\nmax_lines=400\n");
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    f.moved();
    f.write("crates/domain/src/large.rs", &"fn large() {}\n".repeat(410));
    f.write(
        "tools/arch/baseline.toml",
        &format!("{}{}", entry(NEW), size_entry("limit=410")),
    );
    f.write("tools/arch/relocations.toml", &f.witness());
    f.commit();
    assert_rejected(&f, "baseline-grown");
}

#[test]
fn t23_commit_error_variant_move_passes() {
    variant_move("CommitError", "CommitError");
}
#[test]
fn t23_transitions_impl_function_move_passes() {
    let mut f = Fixture::new();
    f.write(
        "crates/domain/Cargo.toml",
        "[package]\nname='olympus-core'\nversion='0.1.0'\nedition='2021'\n",
    );
    f.write(
        "tools/arch/rules.toml",
        "[meta]\nrules=['src-detached-spawn']\n[crate.olympus-core]\n[source.src-detached-spawn]\n",
    );
    let item = ITEM.replace("fn run", "fn transitions");
    f.write(OLD, &item);
    f.regenerate_lock();
    f.commit();
    f.base = f.git(&["rev-parse", "HEAD"]);
    let offset = item.find("tokio::spawn").fixture();
    f.write(OLD, "");
    f.write(NEW, &item);
    f.write("tools/arch/baseline.toml", &entry(NEW));
    let witness = f
        .witness()
        .replace("old_start = 15", &format!("old_start = {offset}"))
        .replace("old_end = 27", &format!("old_end = {}", offset + 12))
        .replace("new_start = 15", &format!("new_start = {offset}"))
        .replace("new_end = 27", &format!("new_end = {}", offset + 12));
    f.write("tools/arch/relocations.toml", &witness);
    f.commit();
    let o = f.arch(&f.base);
    assert!(o.status.success(), "{}", report(&o));
}
