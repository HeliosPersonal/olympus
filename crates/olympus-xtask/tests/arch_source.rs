use olympus_xtask::{Violation, apply_baseline, load_baseline, load_rules, scan_sources};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new(krate: &str, file: &str, source: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "olympus-source-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let path = root.join(format!("crates/{krate}/src/{file}"));
        fs::create_dir_all(
            path.parent()
                .unwrap_or_else(|| panic!("fixture path has no parent")),
        )
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        fs::write(path, source).unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
        Self(root)
    }
    fn scan(&self, extra: &str) -> Vec<Violation> {
        let text = format!(
            "[source.src-no-sqlx]\nallowed_crates=['olympus-postgres','olympus-testkit']\n[source.src-no-axum-outside-api]\nallowed_crates=['olympus-api']\n[source.src-inline-sql]\n[source.src-wall-clock]\nallowed_crates=['olympus-platform','olympus-testkit']\n[source.src-env-read]\nallowed_crates=['olympus-platform']\nallowed_files=['main.rs','wiring.rs']\n[source.src-weak-error]\n[source.src-lint-escape]\n{extra}"
        );
        scan_sources(
            &self.0,
            &load_rules(&text).unwrap_or_else(|error| panic!("fixture operation failed: {error}")),
        )
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn count(krate: &str, file: &str, source: &str, rule: &str) -> usize {
    Fixture::new(krate, file, source)
        .scan("")
        .iter()
        .filter(|v| v.rule == rule)
        .count()
}
macro_rules! case {
    ($name:ident,$krate:expr,$file:expr,$src:expr,$rule:expr,$n:expr) => {
        #[test]
        fn $name() {
            assert_eq!(count($krate, $file, $src, $rule), $n);
        }
    };
}
case!(
    sqlx_use_outside_postgres_is_reported,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/sqlx_use_outside_postgres_is_reported/crates/domain/src/lib.rs"),
    "src-no-sqlx",
    1
);
case!(
    sqlx_derive_attribute_is_reported,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/sqlx_derive_attribute_is_reported/crates/domain/src/lib.rs"),
    "src-no-sqlx",
    1
);
case!(
    sqlx_attribute_is_reported,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/sqlx_attribute_is_reported/crates/domain/src/lib.rs"),
    "src-no-sqlx",
    1
);
case!(
    allowed_crate_may_use_sqlx,
    "olympus-postgres",
    "lib.rs",
    include_str!("fixtures/source/allowed_crate_may_use_sqlx/crates/olympus-postgres/src/lib.rs"),
    "src-no-sqlx",
    0
);
case!(
    axum_outside_api_is_reported,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/axum_outside_api_is_reported/crates/domain/src/lib.rs"),
    "src-no-axum-outside-api",
    1
);
case!(
    api_crate_may_use_axum,
    "olympus-api",
    "lib.rs",
    include_str!("fixtures/source/api_crate_may_use_axum/crates/olympus-api/src/lib.rs"),
    "src-no-axum-outside-api",
    0
);
case!(
    inline_sql_literal_is_reported,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/inline_sql_literal_is_reported/crates/domain/src/lib.rs"),
    "src-inline-sql",
    1
);
case!(
    inline_sql_query_prefix_variant_is_reported,
    "domain",
    "lib.rs",
    include_str!(
        "fixtures/source/inline_sql_query_prefix_variant_is_reported/crates/domain/src/lib.rs"
    ),
    "src-inline-sql",
    1
);
case!(
    non_query_sqlx_call_is_not_inline_sql,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/non_query_sqlx_call_is_not_inline_sql/crates/domain/src/lib.rs"),
    "src-inline-sql",
    0
);
case!(
    include_str_sql_is_accepted,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/include_str_sql_is_accepted/crates/domain/src/lib.rs"),
    "src-inline-sql",
    0
);
case!(
    wall_clock_outside_platform_is_reported,
    "domain",
    "lib.rs",
    include_str!(
        "fixtures/source/wall_clock_outside_platform_is_reported/crates/domain/src/lib.rs"
    ),
    "src-wall-clock",
    3
);
case!(
    platform_crate_may_read_wall_clock,
    "olympus-platform",
    "lib.rs",
    include_str!(
        "fixtures/source/platform_crate_may_read_wall_clock/crates/olympus-platform/src/lib.rs"
    ),
    "src-wall-clock",
    0
);
case!(
    env_read_outside_platform_and_main_is_reported,
    "domain",
    "lib.rs",
    include_str!(
        "fixtures/source/env_read_outside_platform_and_main_is_reported/crates/domain/src/lib.rs"
    ),
    "src-env-read",
    3
);
case!(
    main_rs_may_read_env,
    "domain",
    "main.rs",
    include_str!("fixtures/source/main_rs_may_read_env/crates/domain/src/main.rs"),
    "src-env-read",
    0
);
case!(
    weak_error_types_are_reported,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/weak_error_types_are_reported/crates/domain/src/lib.rs"),
    "src-weak-error",
    7
);
case!(
    typed_error_enum_is_accepted,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/typed_error_enum_is_accepted/crates/domain/src/lib.rs"),
    "src-weak-error",
    0
);
case!(
    unpermitted_allow_is_reported,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/unpermitted_allow_is_reported/crates/domain/src/lib.rs"),
    "src-lint-escape",
    1
);
case!(
    cfg_test_module_is_skipped,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/cfg_test_module_is_skipped/crates/domain/src/lib.rs"),
    "src-no-sqlx",
    0
);
case!(
    cfg_test_function_is_skipped,
    "domain",
    "lib.rs",
    include_str!("fixtures/source/cfg_test_function_is_skipped/crates/domain/src/lib.rs"),
    "src-inline-sql",
    0
);
case!(
    unparsable_file_is_a_violation_not_a_panic,
    "domain",
    "lib.rs",
    include_str!(
        "fixtures/source/unparsable_file_is_a_violation_not_a_panic/crates/domain/src/lib.rs"
    ),
    "src-parse",
    1
);
#[test]
fn permit_requires_reason() {
    let permit = "[[source.src-lint-escape.permit]]\npath='crates/domain/src/lib.rs'\nlint='clippy::unwrap_used'\n";
    for (source, expected) in [
        (
            include_str!(
                "fixtures/source/permit_without_reason_comment_is_reported/crates/domain/src/lib.rs"
            ),
            1,
        ),
        (
            include_str!(
                "fixtures/source/permitted_allow_with_reason_is_accepted/crates/domain/src/lib.rs"
            ),
            0,
        ),
    ] {
        let f = Fixture::new("domain", "lib.rs", source);
        assert_eq!(
            f.scan(permit)
                .iter()
                .filter(|v| v.rule == "src-lint-escape")
                .count(),
            expected
        );
    }
}
#[test]
fn violation_carries_repo_relative_path_and_line() {
    let f = Fixture::new("domain", "lib.rs", "\nuse sqlx::Pool;\n");
    let v = f.scan("");
    let v = v
        .iter()
        .find(|v| v.rule == "src-no-sqlx")
        .unwrap_or_else(|| panic!("missing violation"));
    assert_eq!(v.path, "crates/domain/src/lib.rs");
    assert_eq!(v.line, 2);
    assert!(v.detail.is_empty());
    assert!(!v.message.is_empty());
}
#[test]
fn multiple_source_violations_in_one_file_use_count() {
    let f = Fixture::new("domain", "lib.rs", "use sqlx::A; use sqlx::B;");
    let base = load_baseline(
        "[[allow]]\nrule='src-no-sqlx'\npath='crates/domain/src/lib.rs'\ndetail=''\ncount=1\n",
    )
    .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    let v = apply_baseline(f.scan(""), &base);
    assert_eq!(v.iter().filter(|v| v.rule == "src-no-sqlx").count(), 1);
}
#[test]
fn init_baseline_for_appends_only_named_rules() {
    let f = Fixture::new("domain", "lib.rs", "use sqlx::Pool; use axum::Router;");
    fs::create_dir_all(f.0.join("tools/arch"))
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    fs::write(
        f.0.join("Cargo.toml"),
        "[workspace]\nmembers=['crates/domain']\nresolver='2'\n",
    )
    .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    fs::write(
        f.0.join("crates/domain/Cargo.toml"),
        "[package]\nname='domain'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    fs::write(f.0.join("tools/arch/rules.toml"), "[meta]\nrules=['src-no-sqlx','src-no-axum-outside-api']\n[crate.domain]\n[source.src-no-sqlx]\n[source.src-no-axum-outside-api]\n").unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    let existing = "[[allow]]\nrule='other'\npath='old'\ndetail=''\ncount=1\n";
    fs::write(f.0.join("tools/arch/baseline.toml"), existing)
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("arch")
        .arg("--root")
        .arg(&f.0)
        .args(["--init-baseline-for", "src-no-sqlx"])
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = fs::read_to_string(f.0.join("tools/arch/baseline.toml"))
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    let b =
        load_baseline(&text).unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    assert!(b.allow.iter().any(|e| e.rule == "other"));
    assert!(
        b.allow
            .iter()
            .any(|e| e.rule == "src-no-sqlx" && e.count == Some(1) && e.detail.is_empty())
    );
    assert!(!b.allow.iter().any(|e| e.rule == "src-no-axum-outside-api"));
    let second = std::process::Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("arch")
        .arg("--root")
        .arg(&f.0)
        .args(["--init-baseline-for", "src-no-sqlx"])
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    assert_eq!(second.status.code(), Some(2));
    assert_eq!(
        fs::read_to_string(f.0.join("tools/arch/baseline.toml"))
            .unwrap_or_else(|error| panic!("fixture operation failed: {error}")),
        text
    );
}

#[test]
fn use_declarations_report_matching_paths() {
    for (source, rule) in [
        ("use std::env::var;", "src-env-read"),
        ("use std::time::Instant::now;", "src-wall-clock"),
        ("use sqlx;", "src-no-sqlx"),
        ("use axum;", "src-no-axum-outside-api"),
    ] {
        assert_eq!(
            count("domain", "lib.rs", source, rule),
            1,
            "{source}: {rule}"
        );
    }
}
#[test]
fn impl_error_alias_str_and_box_are_accepted() {
    assert_eq!(
        count(
            "domain",
            "lib.rs",
            "impl A { type Error = &'static str; } impl B { type Error = Box<dyn Error>; }",
            "src-weak-error"
        ),
        0
    );
}

#[test]
fn cfg_test_out_of_line_module_file_is_skipped() {
    let f = Fixture::new("domain", "lib.rs", "#[cfg(test)] mod tests;");
    fs::write(f.0.join("crates/domain/src/tests.rs"), "use sqlx::Pool;")
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    assert_eq!(
        f.scan("")
            .iter()
            .filter(|v| v.rule == "src-no-sqlx")
            .count(),
        0
    );
}

#[test]
fn grouped_use_reports_matched_path_line() {
    let f = Fixture::new("domain", "lib.rs", "use std::{\n    env::var,\n};\n");
    let violations = f.scan("");
    let v = violations
        .iter()
        .find(|v| v.rule == "src-env-read")
        .unwrap_or_else(|| panic!("missing env violation"));
    assert_eq!(v.line, 2);
}

#[test]
fn impl_qualified_string_error_is_reported() {
    assert_eq!(
        count(
            "domain",
            "lib.rs",
            "impl A { type Error = std::string::String; }",
            "src-weak-error"
        ),
        1
    );
}

#[test]
fn cfg_test_path_attribute_file_is_skipped() {
    let f = Fixture::new(
        "domain",
        "lib.rs",
        "#[cfg(test)] #[path=\"fixtures.rs\"] mod tests;",
    );
    fs::write(f.0.join("crates/domain/src/fixtures.rs"), "use sqlx::Pool;")
        .unwrap_or_else(|e| panic!("write fixture: {e}"));
    assert_eq!(
        f.scan("")
            .iter()
            .filter(|v| v.rule == "src-no-sqlx")
            .count(),
        0
    );
}
#[test]
fn nested_inline_module_test_file_is_skipped() {
    let f = Fixture::new("domain", "lib.rs", "mod nested { #[cfg(test)] mod tests; }");
    let path = f.0.join("crates/domain/src/nested/tests.rs");
    fs::create_dir_all(path.parent().unwrap_or_else(|| panic!("missing parent")))
        .unwrap_or_else(|e| panic!("create fixture: {e}"));
    fs::write(path, "use sqlx::Pool;").unwrap_or_else(|e| panic!("write fixture: {e}"));
    assert_eq!(
        f.scan("")
            .iter()
            .filter(|v| v.rule == "src-no-sqlx")
            .count(),
        0
    );
}
#[test]
fn shared_test_and_production_module_file_is_scanned() {
    let f = Fixture::new(
        "domain",
        "lib.rs",
        "#[cfg(test)] #[path=\"shared.rs\"] mod test_shared; #[path=\"shared.rs\"] mod production_shared;",
    );
    fs::write(f.0.join("crates/domain/src/shared.rs"), "use sqlx::Pool;")
        .unwrap_or_else(|e| panic!("write fixture: {e}"));
    assert_eq!(
        f.scan("")
            .iter()
            .filter(|v| v.rule == "src-no-sqlx")
            .count(),
        1
    );
}
#[test]
fn multiline_use_path_reports_path_start() {
    let f = Fixture::new("domain", "lib.rs", "use\n sqlx::Type;");
    let v = f.scan("");
    assert_eq!(
        v.iter()
            .find(|v| v.rule == "src-no-sqlx")
            .unwrap_or_else(|| panic!("missing violation"))
            .line,
        2
    );
}
#[test]
fn grouped_sqlx_use_reports_shared_path_start() {
    let f = Fixture::new("domain", "lib.rs", "use sqlx::{\n Type,\n Row\n};");
    let v = f.scan("");
    let lines: Vec<_> = v
        .iter()
        .filter(|v| v.rule == "src-no-sqlx")
        .map(|v| v.line)
        .collect();
    assert!(!lines.is_empty());
    assert!(lines.iter().all(|line| *line == 1), "{lines:?}");
}

#[test]
fn descendants_of_external_cfg_test_module_are_skipped() {
    let f = Fixture::new("domain", "lib.rs", "#[cfg(test)] mod tests;");
    let src = f.0.join("crates/domain/src");
    fs::write(src.join("tests.rs"), "mod nested;").unwrap_or_else(|e| panic!("write fixture: {e}"));
    fs::create_dir_all(src.join("tests")).unwrap_or_else(|e| panic!("create fixture: {e}"));
    fs::write(src.join("tests/nested.rs"), "use sqlx::Pool;")
        .unwrap_or_else(|e| panic!("write fixture: {e}"));
    assert_eq!(
        f.scan("")
            .iter()
            .filter(|v| v.rule == "src-no-sqlx")
            .count(),
        0
    );
}

#[test]
fn cfg_test_path_with_parent_component_is_skipped() {
    let f = Fixture::new("domain", "lib.rs", "mod nested;");
    let src = f.0.join("crates/domain/src");
    fs::create_dir_all(src.join("nested")).unwrap_or_else(|e| panic!("create fixture: {e}"));
    fs::write(
        src.join("nested/mod.rs"),
        "#[cfg(test)] #[path=\"../test.rs\"] mod tests;",
    )
    .unwrap_or_else(|e| panic!("write fixture: {e}"));
    fs::write(src.join("test.rs"), "use sqlx::Pool;")
        .unwrap_or_else(|e| panic!("write fixture: {e}"));
    assert_eq!(
        f.scan("")
            .iter()
            .filter(|v| v.rule == "src-no-sqlx")
            .count(),
        0
    );
}

#[test]
fn cfg_test_module_referencing_crate_root_is_skipped() {
    let f = Fixture::new("domain", "lib.rs", "#[cfg(test)] mod tests;");
    let src = f.0.join("crates/domain/src");
    fs::create_dir_all(src.join("tests")).unwrap_or_else(|e| panic!("create fixture: {e}"));
    fs::write(
        src.join("tests/mod.rs"),
        "#[path=\"../lib.rs\"] mod shared; use sqlx::Pool;",
    )
    .unwrap_or_else(|e| panic!("write fixture: {e}"));
    assert_eq!(
        f.scan("")
            .iter()
            .filter(|v| v.rule == "src-no-sqlx")
            .count(),
        0
    );
}
