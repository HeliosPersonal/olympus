//! Acceptance tests for the role path scopes and role branch names (AC-02, T2).
//!
//! Pure rules: no git, no database.

use olympus_domain::{
    ids::RunId,
    workflow::{
        analyst_brief::DeclaredInterface,
        role_branch::{branch_name, worktree_dir_name},
        roles::Role,
        scope::{ChangedPath, ScopeRules, ScopeViolation, check_changes, declared_interface_read},
    },
};

const RUN: &str = "01890a5d-ac96-774b-bcce-b302099a8057";

fn run_id() -> RunId {
    RUN.parse().expect("the fixed run id is a UUID")
}

fn changed(status: char, path: &str, old_path: Option<&str>) -> ChangedPath {
    ChangedPath {
        status,
        path: path.to_owned(),
        old_path: old_path.map(str::to_owned),
    }
}

#[test]
fn default_acceptance_is_the_acceptance_directory() {
    let rules = ScopeRules::default_acceptance();

    assert_eq!(rules.qa_paths, vec!["tests/acceptance/".to_owned()]);
    assert!(rules.is_qa_path("tests/acceptance/login.rs"));
    assert!(rules.is_qa_path("tests/acceptance/deep/er.rs"));
    assert!(!rules.is_qa_path("tests/acceptance-other/login.rs"));
    assert!(!rules.is_qa_path("src/tests/acceptance/login.rs"));
    assert!(!rules.is_qa_path("src/lib.rs"));

    let exact = ScopeRules {
        qa_paths: vec!["docs/qa.md".to_owned()],
    };
    assert!(exact.is_qa_path("docs/qa.md"));
    assert!(!exact.is_qa_path("docs/qa.md.bak"));
}

#[test]
fn developer_cannot_touch_qa_paths() {
    let rules = ScopeRules::default_acceptance();
    let cases = [
        changed('M', "tests/acceptance/existing.rs", None),
        changed('D', "tests/acceptance/existing.rs", None),
        changed('A', "tests/acceptance/new.rs", None),
        changed('R', "tests/acceptance/helper.rs", Some("src/helper.rs")),
    ];
    for case in cases {
        let path = case.path.clone();
        assert_eq!(
            check_changes(&rules, Role::Developer, &[case]),
            Err(vec![ScopeViolation::DeveloperTouchedQaPath(path.clone())]),
            "the developer may not change {path}"
        );
    }

    let out_of_scope = check_changes(
        &rules,
        Role::Developer,
        &[changed(
            'R',
            "src/moved.rs",
            Some("tests/acceptance/existing.rs"),
        )],
    )
    .expect_err("moving a QA check out of its directory changes it");
    assert!(
        matches!(
            out_of_scope.as_slice(),
            [ScopeViolation::DeveloperTouchedQaPath(_)]
        ),
        "{out_of_scope:?}"
    );

    assert_eq!(
        check_changes(&rules, Role::Developer, &[changed('M', "src/lib.rs", None)]),
        Ok(())
    );
}

#[test]
fn qa_may_add_acceptance_checks() {
    let rules = ScopeRules::default_acceptance();

    assert_eq!(
        check_changes(
            &rules,
            Role::Qa,
            &[changed('A', "tests/acceptance/login.rs", None)]
        ),
        Ok(())
    );
}

#[test]
fn qa_rejected_outside_scope() {
    let rules = ScopeRules::default_acceptance();

    assert_eq!(
        check_changes(&rules, Role::Qa, &[changed('M', "src/lib.rs", None)]),
        Err(vec![ScopeViolation::QaTouchedOutsideScope(
            "src/lib.rs".to_owned()
        )])
    );

    for (path, old_path) in [
        ("tests/acceptance/a.rs", "src/a.rs"),
        ("src/a.rs", "tests/acceptance/a.rs"),
    ] {
        let violations = check_changes(&rules, Role::Qa, &[changed('R', path, Some(old_path))])
            .expect_err("a rename across the boundary leaves the QA scope");
        assert!(
            matches!(
                violations.as_slice(),
                [ScopeViolation::QaTouchedOutsideScope(_)]
            ),
            "{violations:?}"
        );
    }
}

#[test]
fn all_violations_are_returned() {
    let rules = ScopeRules::default_acceptance();

    assert_eq!(
        check_changes(
            &rules,
            Role::Qa,
            &[
                changed('M', "src/a.rs", None),
                changed('A', "tests/acceptance/ok.rs", None),
                changed('M', "src/b.rs", None),
            ]
        ),
        Err(vec![
            ScopeViolation::QaTouchedOutsideScope("src/a.rs".to_owned()),
            ScopeViolation::QaTouchedOutsideScope("src/b.rs".to_owned()),
        ])
    );
}

#[test]
fn unsafe_paths_and_other_roles_are_refused() {
    let rules = ScopeRules::default_acceptance();
    for path in ["../outside.rs", "/etc/passwd", "a\\b"] {
        for role in [Role::Developer, Role::Qa] {
            let violations = check_changes(&rules, role, &[changed('A', path, None)])
                .expect_err("an unsafe path is refused");
            assert!(
                violations.contains(&ScopeViolation::UnsafePath(path.to_owned())),
                "{path:?}: {violations:?}"
            );
        }
    }
    for role in [Role::Explorer, Role::Analyst, Role::Oracle] {
        assert_eq!(
            check_changes(&rules, role, &[changed('A', "tests/acceptance/a.rs", None)]),
            Err(vec![ScopeViolation::QaTouchedOutsideScope(
                "tests/acceptance/a.rs".to_owned()
            )]),
            "{role:?} may change nothing"
        );
    }
}

#[test]
fn qa_reads_only_declared_interfaces() {
    let interfaces = [DeclaredInterface {
        path: "src/api.rs".to_owned(),
        symbol: "login".to_owned(),
        kind: "function".to_owned(),
        signature: "fn login()".to_owned(),
    }];

    assert_eq!(declared_interface_read(&interfaces, "src/api.rs"), Ok(()));
    for path in ["src/other.rs", "src/api.rs.bak", "src", "./src/api.rs"] {
        assert_eq!(
            declared_interface_read(&interfaces, path),
            Err(ScopeViolation::UndeclaredInterfaceRead(path.to_owned())),
            "{path} is not a declared interface"
        );
    }
}

#[test]
fn branch_names_are_scoped_to_run_and_role() {
    let run = run_id();

    assert_eq!(
        branch_name("FIXTURE-1", run, Role::Developer).as_deref(),
        Some("olympus/fixture-1-099a8057-developer")
    );
    assert_eq!(
        branch_name("FIXTURE-1", run, Role::Qa).as_deref(),
        Some("olympus/fixture-1-099a8057-qa")
    );
    assert_eq!(
        branch_name("../../x", run, Role::Qa).as_deref(),
        Some("olympus/------x-099a8057-qa")
    );
    let long = "A".repeat(45);
    assert_eq!(
        branch_name(&long, run, Role::Qa),
        Some(format!("olympus/{}-099a8057-qa", "a".repeat(40)))
    );
    for key in ["", "///"] {
        assert_eq!(branch_name(key, run, Role::Developer), None, "{key:?}");
    }
    for role in [Role::Explorer, Role::Analyst, Role::Oracle] {
        assert_eq!(branch_name("FIXTURE-1", run, role), None, "{role:?}");
        assert_eq!(worktree_dir_name(run, role), None, "{role:?}");
    }
    assert_eq!(
        worktree_dir_name(run, Role::Developer),
        Some(format!("{RUN}-developer"))
    );
    assert_eq!(worktree_dir_name(run, Role::Qa), Some(format!("{RUN}-qa")));
}

#[test]
fn entries_that_contain_the_qa_directory_are_qa_paths() {
    let rules = ScopeRules::default_acceptance();

    for path in ["tests", "tests/acceptance"] {
        assert!(rules.is_qa_path(path), "{path} holds the QA checks");
        for status in ['A', 'M', 'D', 'T'] {
            assert_eq!(
                check_changes(&rules, Role::Developer, &[changed(status, path, None)]),
                Err(vec![ScopeViolation::DeveloperTouchedQaPath(
                    path.to_owned()
                )]),
                "{status} {path}"
            );
        }
    }
    for path in ["test", "tests/acc", "tests/unit.rs", "src/tests"] {
        assert!(!rules.is_qa_path(path), "{path} is not a QA path");
    }

    let exact = ScopeRules {
        qa_paths: vec!["docs/qa/checks.md".to_owned()],
    };
    for path in ["docs", "docs/qa", "docs/qa/checks.md"] {
        assert!(exact.is_qa_path(path), "{path}");
    }
    assert!(!exact.is_qa_path("docs/q"));
}

#[test]
fn developer_match_ignores_ascii_case() {
    let rules = ScopeRules::default_acceptance();

    for path in [
        "Tests/Acceptance/existing.rs",
        "tests/ACCEPTANCE/new.rs",
        "TESTS",
        "Tests/acceptance",
    ] {
        assert_eq!(
            check_changes(&rules, Role::Developer, &[changed('A', path, None)]),
            Err(vec![ScopeViolation::DeveloperTouchedQaPath(
                path.to_owned()
            )]),
            "{path} is the QA directory on a case-insensitive file system"
        );
    }
    assert_eq!(
        check_changes(
            &rules,
            Role::Qa,
            &[changed('A', "Tests/Acceptance/new.rs", None)]
        ),
        Err(vec![ScopeViolation::QaTouchedOutsideScope(
            "Tests/Acceptance/new.rs".to_owned()
        )]),
        "only the developer match ignores case"
    );
}
