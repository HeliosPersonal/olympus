//! Acceptance tests for schema compatibility across one release (AC-13, T13).
//!
//! The previous release's queries (the corpus named by `deploy/release/baseline.json`) must still
//! PREPARE after the new migrations are applied, so a release can roll back without restoring data.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use olympus_postgres::storage::lint::{lint_dir, lint_sql};
use olympus_testkit::TestDb;
use sqlx::migrate::Migrator;

const DATA_STATEMENTS: [&str; 5] = ["SELECT", "INSERT", "UPDATE", "DELETE", "WITH"];

struct Baseline {
    last_migration_version: i64,
    queries: PathBuf,
}

struct Statement {
    label: String,
    types: Option<String>,
    sql: String,
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root must exist")
}

fn migrations_dir() -> PathBuf {
    repo_root().join("migrations")
}

fn baseline() -> Baseline {
    let path = repo_root().join("deploy/release/baseline.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let value: serde_json::Value = serde_json::from_str(&text).expect("baseline.json is JSON");
    Baseline {
        last_migration_version: value["last_migration_version"]
            .as_i64()
            .expect("last_migration_version is an integer"),
        queries: repo_root().join(
            value["queries_file"]
                .as_str()
                .expect("queries_file is a path"),
        ),
    }
}

/// Reads `-- name:` blocks with an optional `-- types:` line, one statement per block.
fn corpus(path: &Path) -> Vec<Statement> {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read the query corpus {}: {e}", path.display()));
    let mut statements: Vec<Statement> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(label) = line.strip_prefix("-- name:") {
            statements.push(Statement {
                label: label.trim().to_owned(),
                types: None,
                sql: String::new(),
            });
        } else if let Some(types) = line.strip_prefix("-- types:") {
            let current = statements
                .last_mut()
                .expect("-- types: follows a -- name: line");
            current.types = Some(types.trim().to_owned());
        } else if !line.is_empty() && !line.starts_with("--") {
            let current = statements.last_mut().expect("SQL follows a -- name: line");
            if !current.sql.is_empty() {
                current.sql.push(' ');
            }
            current.sql.push_str(line);
        }
    }
    statements
}

async fn migrator_from(dir: &Path) -> Migrator {
    Migrator::new(dir)
        .await
        .unwrap_or_else(|e| panic!("cannot read migrations in {}: {e}", dir.display()))
}

/// The migrations of `all` whose version is at most `version`.
fn up_to(all: &Migrator, version: i64) -> Migrator {
    Migrator {
        migrations: Cow::Owned(
            all.migrations
                .iter()
                .filter(|m| m.version <= version)
                .cloned()
                .collect(),
        ),
        ignore_missing: false,
        locking: true,
        no_tx: false,
    }
}

/// PREPAREs every statement on one session and returns the failures.
async fn prepare_all(pool: &sqlx::PgPool, statements: &[Statement]) -> Vec<String> {
    let mut conn = pool.acquire().await.expect("connection for PREPARE");
    let mut failures = Vec::new();
    for (i, statement) in statements.iter().enumerate() {
        let types = statement
            .types
            .as_deref()
            .map(|t| format!(" ({t})"))
            .unwrap_or_default();
        let sql = format!(
            "PREPARE t13_q{i}{types} AS {}",
            statement.sql.trim_end_matches(';')
        );
        if let Err(e) = sqlx::raw_sql(&sql).execute(&mut *conn).await {
            failures.push(format!("{}: {e}", statement.label));
        }
    }
    sqlx::raw_sql("DEALLOCATE ALL")
        .execute(&mut *conn)
        .await
        .expect("release prepared statements");
    failures
}

#[tokio::test]
async fn previous_release_queries_prepare_after_migration() {
    let base = baseline();
    let statements = corpus(&base.queries);
    assert!(
        statements.len() >= 60,
        "the corpus holds at least 60 statements, found {}",
        statements.len()
    );
    for statement in &statements {
        let head = statement
            .sql
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        assert!(
            DATA_STATEMENTS.contains(&head.as_str()),
            "{} starts with {head}, which is not a data statement",
            statement.label
        );
    }

    let db = TestDb::upgraded_from(0).await;
    let all = migrator_from(&migrations_dir()).await;
    up_to(&all, base.last_migration_version)
        .run(&db.migrator)
        .await
        .expect("apply the migrations up to the baseline");
    let before = prepare_all(&db.app, &statements).await;
    assert!(
        before.is_empty(),
        "queries fail on the baseline schema:\n{}",
        before.join("\n")
    );

    all.run(&db.migrator)
        .await
        .expect("apply the remaining migrations");
    let after = prepare_all(&db.app, &statements).await;
    assert!(
        after.is_empty(),
        "previous release queries fail on the new schema:\n{}",
        after.join("\n")
    );
}

#[test]
fn lint_accepts_current_migrations() {
    let base = baseline();
    let violations = lint_dir(&migrations_dir(), base.last_migration_version)
        .expect("lint the migrations above the baseline");
    let listed: Vec<String> = violations
        .iter()
        .map(|v| format!("{}:{} {}", v.file, v.line, v.rule))
        .collect();
    assert!(
        listed.is_empty(),
        "current migrations break the lint:\n{}",
        listed.join("\n")
    );
}

#[tokio::test]
async fn breaking_migration_is_detected() {
    // Dropping a column that the previous release reads is rejected by the lint.
    let drop = lint_sql(
        "9998_drop_attempts.sql",
        "ALTER TABLE olympus.step DROP COLUMN max_attempts;",
    );
    assert!(
        !drop.is_empty(),
        "DROP COLUMN max_attempts must be rejected"
    );
    assert!(drop.iter().all(|v| v.file == "9998_drop_attempts.sql"));
    let lower = lint_sql(
        "9998_drop_attempts_lower.sql",
        "alter table olympus.step drop column max_attempts;",
    );
    assert!(!lower.is_empty(), "the lint ignores case");

    // Renaming a column that the previous release reads passes until PREPARE runs on the new schema.
    let base = baseline();
    let scratch = tempfile::tempdir().expect("scratch directory");
    for entry in std::fs::read_dir(migrations_dir()).expect("migrations directory") {
        let entry = entry.expect("directory entry");
        if entry.path().extension().is_some_and(|ext| ext == "sql") {
            std::fs::copy(entry.path(), scratch.path().join(entry.file_name()))
                .expect("copy migration");
        }
    }
    std::fs::write(
        scratch.path().join("9999_breaking.sql"),
        "ALTER TABLE olympus.step RENAME COLUMN available_at TO available_after;\n",
    )
    .expect("write the breaking migration");

    let flagged =
        lint_dir(scratch.path(), base.last_migration_version).expect("lint the scratch migrations");
    assert!(
        flagged.iter().any(|v| v.file == "9999_breaking.sql"),
        "the rename is rejected by the lint"
    );

    let statements = corpus(&base.queries);
    let db = TestDb::upgraded_from(0).await;
    let all = migrator_from(scratch.path()).await;
    up_to(&all, base.last_migration_version)
        .run(&db.migrator)
        .await
        .expect("apply the migrations up to the baseline");
    all.run(&db.migrator)
        .await
        .expect("apply the breaking migration");
    let failures = prepare_all(&db.app, &statements).await;
    assert!(
        !failures.is_empty(),
        "previous release queries must fail PREPARE after the rename of available_at"
    );
}

#[test]
fn additive_migration_is_accepted() {
    for (name, sql) in [
        (
            "9997_add_note.sql",
            "ALTER TABLE olympus.step ADD COLUMN note text;",
        ),
        (
            "9997_add_retries.sql",
            "ALTER TABLE olympus.step ADD COLUMN retries int NOT NULL DEFAULT 0;",
        ),
        (
            "9997_new_table.sql",
            "CREATE TABLE olympus.t13_probe (id uuid PRIMARY KEY);",
        ),
    ] {
        let violations = lint_sql(name, sql);
        assert!(
            violations.is_empty(),
            "{name} is additive and must pass the lint, found {} violation(s)",
            violations.len()
        );
    }
}

#[test]
fn lint_rejects_every_rule() {
    let cases = [
        (
            "rename",
            "ALTER TABLE olympus.step RENAME COLUMN available_at TO available_after;",
        ),
        ("drop-table", "DROP TABLE olympus.legacy;"),
        (
            "drop-column",
            "ALTER TABLE olympus.step DROP COLUMN max_attempts;",
        ),
        (
            "drop-constraint",
            "ALTER TABLE olympus.step DROP CONSTRAINT step_status_check;",
        ),
        ("drop-type", "DROP TYPE olympus.step_status;"),
        (
            "set-not-null",
            "ALTER TABLE olympus.step ALTER COLUMN note SET NOT NULL;",
        ),
        (
            "alter-column-type",
            "ALTER TABLE olympus.step ALTER COLUMN note TYPE text;",
        ),
        (
            "add-column-not-null",
            "ALTER TABLE olympus.step ADD COLUMN note text NOT NULL;",
        ),
    ];
    for (rule, sql) in cases {
        let violations = lint_sql("9996_breaking.sql", sql);
        let hit = violations.iter().find(|v| v.rule == rule);
        assert!(
            hit.is_some(),
            "rule {rule} rejects `{sql}`; found {violations:?}"
        );
        assert_eq!(
            hit.map(|v| v.line),
            Some(1),
            "rule {rule} reports the statement line"
        );
    }
}

#[test]
fn lint_allows_expand_only_statements() {
    for sql in [
        "ALTER TABLE olympus.step ADD COLUMN note text NOT NULL DEFAULT '';",
        "ALTER TABLE olympus.step ALTER COLUMN note DROP NOT NULL;",
        "ALTER TABLE olympus.step ALTER COLUMN note SET DEFAULT 'x';",
        "ALTER TABLE olympus.step ADD CONSTRAINT step_note_check CHECK (note <> '');",
        "CREATE INDEX step_note ON olympus.step (note);",
    ] {
        let violations = lint_sql("9995_expand.sql", sql);
        assert!(
            violations.is_empty(),
            "`{sql}` is expand-only; found {violations:?}"
        );
    }
}
