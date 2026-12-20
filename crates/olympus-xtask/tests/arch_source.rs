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

const T4_RULES: &str = "[source.src-file-size]\nmax_lines=400\n[source.src-domain-purity]\n[source.src-handmade-error-body]\nallowed_files=['crates/olympus-api/src/error.rs']\n[source.src-detached-spawn]\n[source.src-adapter-use]\nallowed_crates=['olympus-postgres','olympus-blobstore','olympus-testkit','olympus-core']\nallowed_files=['main.rs','wiring.rs']\n[source.src-test-api-in-prod]\n";
fn t4_count(krate: &str, file: &str, source: &str, rule: &str) -> usize {
    Fixture::new(krate, file, source)
        .scan(T4_RULES)
        .iter()
        .filter(|v| v.rule == rule)
        .count()
}
#[test]
fn t4_file_size_excludes_comments_and_test_items() {
    let code = "fn f() {}\n".repeat(401);
    assert_eq!(t4_count("domain", "lib.rs", &code, "src-file-size"), 1);
    let comments = format!(
        "{}/*\n{}*/\n#[cfg(test)] mod tests {{\n{}\n}}",
        "// comment\n".repeat(405),
        "comment\n".repeat(405),
        "fn f() {}\n".repeat(405)
    );
    assert_eq!(t4_count("domain", "lib.rs", &comments, "src-file-size"), 0);
}
#[test]
fn t4_domain_purity_and_scope() {
    for source in [
        "async fn f() {}",
        "async fn f() { x.await; }",
        "use tokio::x;",
        "use futures::x;",
        "use std::fs::x;",
        "use std::net::x;",
        "use std::process::x;",
        "use std::thread::x;",
        "use std::env::x;",
    ] {
        assert!(
            t4_count("olympus-domain", "lib.rs", source, "src-domain-purity") > 0,
            "{source}"
        );
        assert_eq!(
            t4_count("olympus-api", "lib.rs", source, "src-domain-purity"),
            0,
            "{source}"
        );
    }
    assert_eq!(
        t4_count("olympus-domain", "lib.rs", "fn f() {}", "src-domain-purity"),
        0
    );
}
#[test]
fn t4_error_body_and_exemption() {
    let bad = "fn f() { json!({\"error\": \"bad\"}); }";
    assert_eq!(
        t4_count("olympus-api", "lib.rs", bad, "src-handmade-error-body"),
        1
    );
    assert_eq!(
        t4_count("olympus-api", "error.rs", bad, "src-handmade-error-body"),
        0
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            "fn f() { json!({\"message\": \"ok\"}); }",
            "src-handmade-error-body"
        ),
        0
    );
}
#[test]
fn t4_spawn_requires_permit_and_reason() {
    let permit = format!(
        "{T4_RULES}[[source.src-detached-spawn.permit]]\npath='crates/domain/src/lib.rs'\n"
    );
    for (source, expected) in [
        ("fn f() {\n tokio::spawn(x);\n}", 1),
        ("fn f() {\n // reason: supervised\n tokio::spawn(x);\n}", 0),
    ] {
        let f = Fixture::new("domain", "lib.rs", source);
        assert_eq!(
            f.scan(&permit)
                .iter()
                .filter(|v| v.rule == "src-detached-spawn")
                .count(),
            expected
        );
    }
    for path in [
        "tokio::spawn",
        "task::spawn",
        "thread::spawn",
        "spawn_blocking",
    ] {
        assert!(
            t4_count(
                "domain",
                "lib.rs",
                &format!("fn f() {{ {path}(x); }}"),
                "src-detached-spawn"
            ) > 0,
            "{path}"
        );
    }
}
#[test]
fn t4_adapter_paths_and_exemptions() {
    for source in [
        "use olympus_postgres::Repo;",
        "fn f() { olympus_blobstore::open(); }",
    ] {
        assert!(t4_count("olympus-api", "lib.rs", source, "src-adapter-use") > 0);
        for krate in [
            "olympus-core",
            "olympus-testkit",
            "olympus-postgres",
            "olympus-blobstore",
        ] {
            assert_eq!(
                t4_count(krate, "lib.rs", source, "src-adapter-use"),
                0,
                "{krate}"
            );
        }
        for file in ["main.rs", "wiring.rs"] {
            assert_eq!(t4_count("olympus-api", file, source, "src-adapter-use"), 0);
        }
    }
}
#[test]
fn t4_testing_api_visibility() {
    for item in [
        "fn f() {}",
        "struct S;",
        "enum E {}",
        "trait T {}",
        "mod m {}",
        "const C: u8 = 0;",
        "static S: u8 = 0;",
        "use x::Y;",
    ] {
        for cfg in ["feature = \"testing\"", "any(test, feature = \"testing\")"] {
            let src = format!("#[cfg({cfg})] pub {item}");
            assert_eq!(
                t4_count("olympus-api", "lib.rs", &src, "src-test-api-in-prod"),
                1,
                "{src}"
            );
            assert_eq!(
                t4_count("olympus-testkit", "lib.rs", &src, "src-test-api-in-prod"),
                0
            );
        }
    }
    for vis in ["", "pub(crate) ", "pub(super) "] {
        let src = format!("#[cfg(feature = \"testing\")] {vis}fn f() {{}}");
        assert_eq!(
            t4_count("olympus-api", "lib.rs", &src, "src-test-api-in-prod"),
            0
        );
    }
}

#[test]
fn t4_checked_in_fixtures() {
    assert_eq!(
        t4_count(
            "olympus-domain",
            "lib.rs",
            include_str!("fixtures/source/t4_domain_bad/crates/olympus-domain/src/lib.rs"),
            "src-domain-purity"
        ),
        1,
        "t4_domain_bad"
    );
    assert_eq!(
        t4_count(
            "olympus-domain",
            "lib.rs",
            include_str!("fixtures/source/t4_domain_good/crates/olympus-domain/src/lib.rs"),
            "src-domain-purity"
        ),
        0,
        "t4_domain_good"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_error_bad/crates/olympus-api/src/lib.rs"),
            "src-handmade-error-body"
        ),
        1,
        "t4_error_bad"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_error_good/crates/olympus-api/src/lib.rs"),
            "src-handmade-error-body"
        ),
        0,
        "t4_error_good"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_spawn_bad/crates/olympus-api/src/lib.rs"),
            "src-detached-spawn"
        ),
        1,
        "t4_spawn_bad"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_spawn_good/crates/olympus-api/src/lib.rs"),
            "src-detached-spawn"
        ),
        0,
        "t4_spawn_good"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_adapter_bad/crates/olympus-api/src/lib.rs"),
            "src-adapter-use"
        ),
        1,
        "t4_adapter_bad"
    );
    assert_eq!(
        t4_count(
            "olympus-core",
            "lib.rs",
            include_str!("fixtures/source/t4_adapter_good/crates/olympus-core/src/lib.rs"),
            "src-adapter-use"
        ),
        0,
        "t4_adapter_good"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_api_bad/crates/olympus-api/src/lib.rs"),
            "src-test-api-in-prod"
        ),
        1,
        "t4_api_bad"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_api_good/crates/olympus-api/src/lib.rs"),
            "src-test-api-in-prod"
        ),
        0,
        "t4_api_good"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_size_bad/crates/olympus-api/src/lib.rs"),
            "src-file-size"
        ),
        1,
        "t4_size_bad"
    );
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            include_str!("fixtures/source/t4_size_good/crates/olympus-api/src/lib.rs"),
            "src-file-size"
        ),
        0,
        "t4_size_good"
    );
}

fn size_workspace(lines: usize, limit: u32) -> Fixture {
    let f = Fixture::new("domain", "lib.rs", &"fn f() {}\n".repeat(lines));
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
    fs::write(
        f.0.join("tools/arch/rules.toml"),
        "[meta]\nrules=['src-file-size']\n[crate.domain]\n[source.src-file-size]\nmax_lines=400\n",
    )
    .unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    fs::write(f.0.join("tools/arch/baseline.toml"), format!("[[allow]]\nrule='src-file-size'\npath='crates/domain/src/lib.rs'\ndetail=''\nlimit={limit}\n")).unwrap_or_else(|error| panic!("fixture operation failed: {error}"));
    f
}
fn size_check(f: &Fixture) -> Vec<Violation> {
    olympus_xtask::run_arch(&f.0, &Default::default())
        .unwrap_or_else(|error| panic!("fixture operation failed: {error}"))
}
#[test]
fn baseline_limit_allows_current_size() {
    let f = size_workspace(410, 410);
    assert!(f.scan(T4_RULES).iter().any(|v| v.rule == "src-file-size"));
    assert!(size_check(&f).is_empty());
}
#[test]
fn limit_above_current_size_is_stale() {
    let violations = size_check(&size_workspace(410, 420));
    assert!(violations.iter().any(|v| v.rule == "baseline-stale"
        && v.message.contains("420")
        && v.message.contains("410")));
}
#[test]
fn file_above_its_limit_is_reported() {
    assert!(
        size_check(&size_workspace(420, 410))
            .iter()
            .any(|v| v.rule == "src-file-size")
    );
}
#[test]
fn file_now_under_400_makes_its_entry_stale() {
    assert!(
        size_check(&size_workspace(400, 410))
            .iter()
            .any(|v| v.rule == "baseline-stale")
    );
}
#[test]
fn shrink_baseline_lowers_a_limit() {
    let f = size_workspace(410, 420);
    assert!(olympus_xtask::write_baseline(&f.0, false).unwrap());
    let text = fs::read_to_string(f.0.join("tools/arch/baseline.toml")).unwrap();
    let baseline = load_baseline(&text).unwrap();
    assert_eq!(
        baseline
            .allow
            .iter()
            .find(|a| a.rule == "src-file-size")
            .unwrap()
            .limit,
        Some(410)
    );
}
#[test]
fn raised_limit_is_grown() {
    let parse = |limit| {
        load_baseline(&format!("[[allow]]\nrule='src-file-size'\npath='crates/domain/src/lib.rs'\ndetail=''\nlimit={limit}\n")).unwrap()
    };
    assert!(
        olympus_xtask::check_growth(&parse(410), &["src-file-size".into()], &parse(420))
            .iter()
            .any(|v| v.rule == "baseline-grown")
    );
}

#[test]
fn async_in_domain_is_reported() {
    assert_eq!(
        t4_count(
            "olympus-domain",
            "lib.rs",
            "async fn f() {}",
            "src-domain-purity"
        ),
        1
    );
}
#[test]
fn await_in_domain_is_reported() {
    assert_eq!(
        t4_count(
            "olympus-domain",
            "lib.rs",
            "fn f() { x.await; }",
            "src-domain-purity"
        ),
        1
    );
}
#[test]
fn pure_domain_code_is_accepted() {
    assert_eq!(
        t4_count("olympus-domain", "lib.rs", "fn f() {}", "src-domain-purity"),
        0
    );
}
#[test]
fn domain_purity_does_not_apply_to_other_crates() {
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            "async fn f() {}",
            "src-domain-purity"
        ),
        0
    );
}
#[test]
fn handmade_error_json_is_reported() {
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            "fn f() { json!({\"error\":\"bad\"}); }",
            "src-handmade-error-body"
        ),
        1
    );
}
#[test]
fn json_without_error_key_is_accepted() {
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            "fn f() { json!({\"message\":\"bad\"}); }",
            "src-handmade-error-body"
        ),
        0
    );
}
#[test]
fn error_module_is_exempt() {
    assert_eq!(
        t4_count(
            "olympus-api",
            "error.rs",
            "fn f() { json!({\"error\":\"bad\"}); }",
            "src-handmade-error-body"
        ),
        0
    );
}
#[test]
fn detached_spawn_is_reported() {
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            "fn f() { tokio::spawn(x); }",
            "src-detached-spawn"
        ),
        1
    );
}
#[test]
fn adapter_crate_path_in_api_handler_is_reported() {
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            "use olympus_postgres::Repo;",
            "src-adapter-use"
        ),
        1
    );
}
#[test]
fn composition_root_may_name_adapter_crates() {
    assert_eq!(
        t4_count(
            "olympus-api",
            "main.rs",
            "use olympus_postgres::Repo;",
            "src-adapter-use"
        ),
        0
    );
}
#[test]
fn testkit_may_name_adapter_crates() {
    assert_eq!(
        t4_count(
            "olympus-testkit",
            "lib.rs",
            "use olympus_postgres::Repo;",
            "src-adapter-use"
        ),
        0
    );
}
#[test]
fn core_may_name_adapter_crates_until_t20() {
    assert_eq!(
        t4_count(
            "olympus-core",
            "lib.rs",
            "use olympus_postgres::Repo;",
            "src-adapter-use"
        ),
        0
    );
}
#[test]
fn non_exempt_crate_cannot_name_adapter_crates() {
    assert_eq!(
        t4_count(
            "olympus-domain",
            "lib.rs",
            "use olympus_blobstore::Repo;",
            "src-adapter-use"
        ),
        1
    );
}
#[test]
fn private_item_behind_testing_feature_is_accepted() {
    assert_eq!(
        t4_count(
            "olympus-api",
            "lib.rs",
            "#[cfg(feature = \"testing\")] fn f() {}",
            "src-test-api-in-prod"
        ),
        0
    );
}
#[test]
fn testkit_crate_is_exempt() {
    assert_eq!(
        t4_count(
            "olympus-testkit",
            "lib.rs",
            "#[cfg(feature = \"testing\")] pub fn f() {}",
            "src-test-api-in-prod"
        ),
        0
    );
}

#[test]
fn file_over_400_code_lines_is_reported() {
    assert_eq!(
        t4_count(
            "domain",
            "lib.rs",
            &"fn f() {}\n".repeat(401),
            "src-file-size"
        ),
        1
    );
}
#[test]
fn blank_and_comment_lines_do_not_count() {
    let s = format!(
        "{}{}",
        "fn f() {}\n".repeat(400),
        "\n// comment\n".repeat(10)
    );
    assert_eq!(t4_count("domain", "lib.rs", &s, "src-file-size"), 0);
}
#[test]
fn block_comment_lines_do_not_count() {
    let s = format!(
        "{}/*\n{}*/\n",
        "fn f() {}\n".repeat(400),
        "comment\n".repeat(10)
    );
    assert_eq!(t4_count("domain", "lib.rs", &s, "src-file-size"), 0);
}
#[test]
fn test_module_lines_do_not_count() {
    let s = format!(
        "{}#[cfg(test)] mod tests {{\n{} }}",
        "fn f() {}\n".repeat(400),
        "fn f() {}\n".repeat(10)
    );
    assert_eq!(t4_count("domain", "lib.rs", &s, "src-file-size"), 0);
}
#[test]
fn forbidden_domain_paths_are_reported() {
    for path in [
        "tokio::x",
        "futures::x",
        "std::fs::x",
        "std::net::x",
        "std::process::x",
        "std::thread::x",
        "std::env::x",
    ] {
        assert!(
            t4_count(
                "olympus-domain",
                "lib.rs",
                &format!("use {path};"),
                "src-domain-purity"
            ) > 0,
            "{path}"
        );
    }
}
fn spawn_permit(source: &str) -> usize {
    let f = Fixture::new("domain", "lib.rs", source);
    f.scan(&format!(
        "{T4_RULES}[[source.src-detached-spawn.permit]]\npath='crates/domain/src/lib.rs'\n"
    ))
    .iter()
    .filter(|v| v.rule == "src-detached-spawn")
    .count()
}
#[test]
fn permitted_spawn_with_reason_is_accepted() {
    assert_eq!(
        spawn_permit("fn f() {\n// reason: supervised\ntokio::spawn(x);\n}"),
        0
    );
}
#[test]
fn permit_without_reason_comment_is_reported_for_spawn() {
    assert_eq!(spawn_permit("fn f() {\ntokio::spawn(x);\n}"), 1);
}
#[test]
fn pub_item_behind_testing_feature_is_reported() {
    t4_testing_api_visibility();
}
#[test]
fn restricted_visibility_item_is_accepted() {
    for vis in ["pub(crate)", "pub(super)", "pub(in crate)"] {
        let s = format!("#[cfg(feature = \"testing\")] {vis} fn f() {{}}");
        assert_eq!(
            t4_count("olympus-api", "lib.rs", &s, "src-test-api-in-prod"),
            0,
            "{vis}"
        );
    }
}

#[test]
fn inline_block_comment_opening_excludes_following_comment_lines() {
    let source = format!(
        "{}const X: i32 = 1; /*\n{}*/\n",
        "fn f() {}\n".repeat(399),
        "comment\n".repeat(10)
    );
    assert_eq!(t4_count("domain", "lib.rs", &source, "src-file-size"), 0);
}

#[test]
fn nested_block_comments_do_not_end_at_inner_closer() {
    let source = format!(
        "{}/* outer\n/* inner */\n{}*/\n",
        "fn f() {}\n".repeat(400),
        "comment\n".repeat(10)
    );
    assert_eq!(t4_count("domain", "lib.rs", &source, "src-file-size"), 0);
}

#[test]
fn stale_limit_reports_actual_count_below_threshold() {
    let violations = size_check(&size_workspace(399, 410));
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "baseline-stale" && v.message.contains("399")),
        "{}",
        violations
            .iter()
            .map(|v| v.message.as_str())
            .collect::<Vec<_>>()
            .join("; ")
    );
}

#[test]
fn multiline_raw_string_comment_markers_do_not_hide_following_code() {
    let source = format!(
        "const TEXT: &str = r#\"\nquote \" and /*\n\"#;\n{}",
        "fn f() {}\n".repeat(401)
    );
    let fixture = Fixture::new("domain", "lib.rs", &source);
    let violations = fixture.scan(T4_RULES);
    assert!(
        !violations.iter().any(|v| v.rule == "src-parse"),
        "fixture must parse"
    );
    assert!(
        violations.iter().any(|v| v.rule == "src-file-size"),
        "following code must count"
    );
}

#[test]
fn quote_character_literal_does_not_hide_following_code() {
    let source = format!(
        "const QUOTE: char = '\"';\nconst TEXT: &str = \"/*\";\n{}",
        "fn f() {}\n".repeat(401)
    );
    let fixture = Fixture::new("domain", "lib.rs", &source);
    let violations = fixture.scan(T4_RULES);
    assert!(
        !violations.iter().any(|v| v.rule == "src-parse"),
        "fixture must parse"
    );
    assert!(
        violations.iter().any(|v| v.rule == "src-file-size"),
        "following code must count"
    );
}

#[test]
fn multiline_raw_c_string_comment_markers_do_not_hide_following_code() {
    let source = format!(
        "const TEXT: &core::ffi::CStr = cr#\"\nquote \" and /*\n\"#;\n{}",
        "fn f() {}\n".repeat(401)
    );
    let fixture = Fixture::new("domain", "lib.rs", &source);
    let violations = fixture.scan(T4_RULES);
    assert!(
        !violations.iter().any(|v| v.rule == "src-parse"),
        "fixture must parse"
    );
    assert!(
        violations.iter().any(|v| v.rule == "src-file-size"),
        "following code must count"
    );
}

#[test]
fn testing_api_any_with_trailing_comma_is_reported() {
    let source = "#[cfg(any(test, feature = \"testing\",))] pub fn f() {}";
    let f = Fixture::new("olympus-api", "lib.rs", source);
    let violations = f.scan(T4_RULES);
    assert!(!violations.iter().any(|v| v.rule == "src-parse"));
    assert_eq!(
        violations
            .iter()
            .filter(|v| v.rule == "src-test-api-in-prod")
            .count(),
        1
    );
}

#[test]
fn testing_api_any_with_reordered_arguments_is_reported() {
    let source = "#[cfg(any(feature = \"testing\", test))] pub fn f() {}";
    let f = Fixture::new("olympus-api", "lib.rs", source);
    let violations = f.scan(T4_RULES);
    assert!(!violations.iter().any(|v| v.rule == "src-parse"));
    assert_eq!(
        violations
            .iter()
            .filter(|v| v.rule == "src-test-api-in-prod")
            .count(),
        1
    );
}

#[test]
fn detached_spawn_function_path_is_reported() {
    let source = "fn f() { let spawn = tokio::spawn; }";
    let violations = Fixture::new("domain", "lib.rs", source).scan(T4_RULES);
    assert!(!violations.iter().any(|v| v.rule == "src-parse"));
    assert_eq!(
        violations
            .iter()
            .filter(|v| v.rule == "src-detached-spawn")
            .count(),
        1
    );
}

#[test]
fn detached_spawn_use_path_is_reported() {
    let source = "use tokio::spawn;";
    let violations = Fixture::new("domain", "lib.rs", source).scan(T4_RULES);
    assert!(!violations.iter().any(|v| v.rule == "src-parse"));
    assert_eq!(
        violations
            .iter()
            .filter(|v| v.rule == "src-detached-spawn")
            .count(),
        1
    );
}

#[test]
fn unpermitted_disallowed_methods_allow_is_reported() {
    let source = "#[allow(clippy::disallowed_methods)]\nfn f() {}";
    let violations = Fixture::new("domain", "lib.rs", source).scan("");
    assert_eq!(
        violations
            .iter()
            .filter(|v| v.rule == "src-lint-escape")
            .count(),
        1
    );
}
