use olympus_core::testing::TestDb;
use sqlx::Row;

#[tokio::test]
async fn fresh_database_applies_migrations_in_order() {
    let db = TestDb::fresh().await;
    let mut expected: Vec<i64> =
        std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".sql"))
            .map(|name| name.split('_').next().unwrap().parse().unwrap())
            .collect();
    expected.sort_unstable();
    let actual: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&db.migrator)
            .await
            .unwrap();
    println!("migration order: {actual:?}");
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn app_role_has_no_memberships() {
    let db = TestDb::fresh().await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_auth_members m JOIN pg_roles r ON r.oid = m.member WHERE r.rolname IN ('olympus_app', 'olympus_backup')")
        .fetch_one(&db.admin).await.unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn role_limits_are_configured() {
    let db = TestDb::fresh().await;
    let row =
        sqlx::query("SELECT rolconnlimit, rolconfig FROM pg_roles WHERE rolname = 'olympus_app'")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(row.get::<i32, _>("rolconnlimit"), 20);
    let config: Vec<String> = row.get("rolconfig");
    for value in [
        "statement_timeout=15s",
        "lock_timeout=3s",
        "idle_in_transaction_session_timeout=30s",
    ] {
        assert!(
            config.iter().any(|entry| entry == value),
            "missing {value}: {config:?}"
        );
    }
    let timeout: String = sqlx::query_scalar("SHOW statement_timeout")
        .fetch_one(&db.app)
        .await
        .unwrap();
    assert_eq!(timeout, "15s");
}

#[tokio::test]
async fn runtime_role_cannot_run_ddl() {
    let db = TestDb::fresh().await;
    for statement in [
        "CREATE TABLE olympus.x(a int)",
        "ALTER TABLE olympus._sqlx_migrations ADD COLUMN x int",
        "DROP TABLE olympus._sqlx_migrations",
        "CREATE SCHEMA s",
        "TRUNCATE olympus._sqlx_migrations",
        "CREATE FUNCTION olympus.x() RETURNS int LANGUAGE sql AS 'SELECT 1'",
    ] {
        let error = sqlx::query(statement).execute(&db.app).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501"),
            "{statement}: {error}"
        );
    }
}

#[tokio::test]
async fn execution_tables_carry_project_id() {
    use olympus_core::storage::schema::{APPEND_ONLY_TABLES, MUTABLE_TABLES};
    let db = TestDb::fresh().await;
    for table in MUTABLE_TABLES.iter().chain(APPEND_ONLY_TABLES) {
        if ["project", "audit_checkpoint", "audit_event"].contains(table) {
            continue;
        }
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema = 'olympus' AND table_name = $1 AND column_name = 'project_id' AND data_type = 'uuid' AND is_nullable = 'NO'")
            .bind(table).fetch_one(&db.admin).await.unwrap();
        assert_eq!(count, 1, "{table}");
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema = 'olympus' AND column_name LIKE '%workspace%'")
        .fetch_one(&db.admin).await.unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn grants_matrix_is_classified() {
    use olympus_core::storage::schema::{APPEND_ONLY_TABLES, MUTABLE_TABLES};
    let db = TestDb::fresh().await;
    let tables: Vec<String> = sqlx::query_scalar("SELECT table_name FROM information_schema.tables WHERE table_schema='olympus' AND table_type='BASE TABLE' AND table_name <> '_sqlx_migrations' ORDER BY table_name")
        .fetch_all(&db.admin).await.unwrap();
    for table in &tables {
        let append = APPEND_ONLY_TABLES.contains(&table.as_str());
        let mutable = MUTABLE_TABLES.contains(&table.as_str());
        assert_ne!(
            append, mutable,
            "table {table} must appear in exactly one classification"
        );
        let mut actual: Vec<String> = sqlx::query_scalar("SELECT privilege_type FROM information_schema.role_table_grants WHERE table_schema='olympus' AND table_name=$1 AND grantee='olympus_app' ORDER BY privilege_type")
            .bind(table).fetch_all(&db.admin).await.unwrap();
        let expected = if append {
            vec!["INSERT", "SELECT"]
        } else {
            vec!["INSERT", "SELECT", "UPDATE"]
        };
        actual.sort();
        assert_eq!(actual, expected, "{table}");
        let backup: Vec<String> = sqlx::query_scalar("SELECT privilege_type FROM information_schema.role_table_grants WHERE table_schema='olympus' AND table_name=$1 AND grantee='olympus_backup' ORDER BY privilege_type")
            .bind(table).fetch_all(&db.admin).await.unwrap();
        assert_eq!(backup, ["SELECT"], "{table}");
    }
    for table in APPEND_ONLY_TABLES.iter().chain(MUTABLE_TABLES) {
        assert!(
            tables.iter().any(|actual| actual == table),
            "missing {table}"
        );
    }
}

#[tokio::test]
async fn append_only_tables_deny_update_delete_truncate() {
    use olympus_core::storage::schema::APPEND_ONLY_TABLES;
    let db = TestDb::fresh().await;
    for table in APPEND_ONLY_TABLES {
        for statement in [
            format!(
                "UPDATE olympus.{table} SET {} = {}",
                if *table == "audit_checkpoint" {
                    "checkpoint_date"
                } else {
                    "id"
                },
                if *table == "audit_checkpoint" {
                    "checkpoint_date"
                } else {
                    "id"
                }
            ),
            format!("DELETE FROM olympus.{table}"),
            format!("TRUNCATE olympus.{table}"),
        ] {
            let err = sqlx::query(&statement).execute(&db.app).await.unwrap_err();
            assert_eq!(
                err.as_database_error().and_then(|e| e.code()).as_deref(),
                Some("42501"),
                "{statement}: {err}"
            );
        }
    }
}

#[tokio::test]
async fn audit_event_project_id_is_nullable_fk() {
    let db = TestDb::fresh().await;
    let nullable: String = sqlx::query_scalar("SELECT is_nullable FROM information_schema.columns WHERE table_schema='olympus' AND table_name='audit_event' AND column_name='project_id'")
        .fetch_one(&db.admin).await.unwrap();
    assert_eq!(nullable, "YES");
    let fk: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM information_schema.key_column_usage k JOIN information_schema.table_constraints c USING (constraint_catalog, constraint_schema, constraint_name) WHERE k.table_schema='olympus' AND k.table_name='audit_event' AND k.column_name='project_id' AND c.constraint_type='FOREIGN KEY')")
        .fetch_one(&db.admin).await.unwrap();
    assert!(fk);
}

#[tokio::test]
async fn schema_is_owned_by_migrator() {
    let db = TestDb::fresh().await;
    let wrong: Vec<String> = sqlx::query_scalar("SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace JOIN pg_roles r ON r.oid=c.relowner WHERE n.nspname='olympus' AND r.rolname <> 'olympus_migrator'")
        .fetch_all(&db.admin).await.unwrap();
    assert!(wrong.is_empty(), "wrong owners: {wrong:?}");
}

async fn seed_audit(db: &TestDb) {
    for _ in 0..10 {
        sqlx::query("INSERT INTO olympus.audit_event (id, actor, event_name, schema_version, payload, occurred_at) VALUES (gen_random_uuid(), 'system', 'audit.event.created', 1, '{}', '2026-01-01T00:00:00Z')")
            .execute(&db.app).await.unwrap();
    }
}

#[tokio::test]
async fn audit_chain_links_rows() {
    let db = TestDb::fresh().await;
    seed_audit(&db).await;
    let rows = sqlx::query("SELECT prev_hash, row_hash FROM olympus.audit_event ORDER BY seq")
        .fetch_all(&db.admin)
        .await
        .unwrap();
    assert_eq!(rows.len(), 10);
    let mut previous = vec![0_u8; 32];
    for row in rows {
        assert_eq!(row.get::<Vec<u8>, _>("prev_hash"), previous);
        previous = row.get("row_hash");
        assert_eq!(previous.len(), 32);
    }
}

#[tokio::test]
async fn audit_checkpoint_verifies() {
    use olympus_core::storage::audit::{self, AuditVerification};
    use olympus_core::testing::ManualClock;
    let db = TestDb::fresh().await;
    seed_audit(&db).await;
    let clock = ManualClock::new(chrono::Utc::now());
    let first = audit::write_checkpoint(&db.app, &clock).await.unwrap();
    let second = audit::write_checkpoint(&db.app, &clock).await.unwrap();
    assert_eq!(first.last_seq, second.last_seq);
    assert_eq!(first.last_hash, second.last_hash);
    assert_eq!(first.row_count, second.row_count);
    assert!(matches!(
        audit::verify(&db.app, first.checkpoint_date).await.unwrap(),
        AuditVerification::Ok { rows: 10, .. }
    ));
}

#[tokio::test]
async fn tampered_audit_row_fails_verification() {
    use olympus_core::storage::audit::{self, AuditFailure, AuditVerification};
    use olympus_core::testing::ManualClock;
    let db = TestDb::fresh().await;
    seed_audit(&db).await;
    let checkpoint = audit::write_checkpoint(&db.app, &ManualClock::new(chrono::Utc::now()))
        .await
        .unwrap();
    sqlx::query("ALTER TABLE olympus.audit_event DISABLE TRIGGER USER")
        .execute(&db.admin)
        .await
        .unwrap();
    let seq: i64 = sqlx::query_scalar("UPDATE olympus.audit_event SET payload = '{\"tampered\":true}' WHERE seq = (SELECT min(seq) FROM olympus.audit_event) RETURNING seq")
        .fetch_one(&db.admin).await.unwrap();
    assert!(
        matches!(audit::verify(&db.app, checkpoint.checkpoint_date).await.unwrap(), AuditVerification::Tampered { first_bad_seq: Some(s), failure: AuditFailure::RowHashMismatch } if s == seq)
    );
}

#[tokio::test]
async fn deleted_last_audit_row_fails_checkpoint() {
    use olympus_core::storage::audit::{self, AuditFailure, AuditVerification};
    use olympus_core::testing::ManualClock;
    let db = TestDb::fresh().await;
    seed_audit(&db).await;
    let checkpoint = audit::write_checkpoint(&db.app, &ManualClock::new(chrono::Utc::now()))
        .await
        .unwrap();
    sqlx::query("ALTER TABLE olympus.audit_event DISABLE TRIGGER USER")
        .execute(&db.admin)
        .await
        .unwrap();
    sqlx::query(
        "DELETE FROM olympus.audit_event WHERE seq = (SELECT max(seq) FROM olympus.audit_event)",
    )
    .execute(&db.admin)
    .await
    .unwrap();
    assert!(matches!(
        audit::verify(&db.app, checkpoint.checkpoint_date)
            .await
            .unwrap(),
        AuditVerification::Tampered {
            failure: AuditFailure::CheckpointMismatch,
            ..
        }
    ));
}

#[tokio::test]
async fn deleted_audit_row_fails_verification() {
    use olympus_core::storage::audit::{self, AuditFailure, AuditVerification};
    use olympus_core::testing::ManualClock;
    let db = TestDb::fresh().await;
    seed_audit(&db).await;
    let checkpoint = audit::write_checkpoint(&db.app, &ManualClock::new(chrono::Utc::now()))
        .await
        .unwrap();
    sqlx::query("ALTER TABLE olympus.audit_event DISABLE TRIGGER USER")
        .execute(&db.admin)
        .await
        .unwrap();
    sqlx::query("DELETE FROM olympus.audit_event WHERE seq = (SELECT seq FROM olympus.audit_event ORDER BY seq OFFSET 4 LIMIT 1)").execute(&db.admin).await.unwrap();
    assert!(matches!(
        audit::verify(&db.app, checkpoint.checkpoint_date)
            .await
            .unwrap(),
        AuditVerification::Tampered {
            failure: AuditFailure::ChainBroken,
            ..
        }
    ));
}

#[tokio::test]
async fn lock_timeout_is_enforced() {
    let db = TestDb::fresh().await;
    let mut tx = db.migrator.begin().await.unwrap();
    sqlx::query("LOCK TABLE olympus.run IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await
        .unwrap();
    let start = std::time::Instant::now();
    let err = sqlx::query("SELECT * FROM olympus.run FOR UPDATE")
        .execute(&db.app)
        .await
        .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("55P03")
    );
    assert!((2500..=6000).contains(&start.elapsed().as_millis()));
}

#[tokio::test]
async fn enum_labels_match_contract() {
    let db = TestDb::fresh().await;
    for (name, expected) in [
        (
            "node_kind",
            vec!["agent", "llm", "gate", "human", "wait", "join", "operation"],
        ),
        (
            "run_status",
            vec![
                "running",
                "blocked",
                "cancelling",
                "succeeded",
                "failed",
                "cancelled",
            ],
        ),
        (
            "step_status",
            vec![
                "pending",
                "ready",
                "claimed",
                "waiting",
                "succeeded",
                "failed",
                "rejected",
                "blocked",
                "cancelled",
            ],
        ),
        (
            "attempt_status",
            vec![
                "started",
                "suspended",
                "succeeded",
                "failed",
                "abandoned",
                "cancelled",
            ],
        ),
        ("approval_decision", vec!["approved", "rejected"]),
    ] {
        let labels: Vec<String> = sqlx::query_scalar("SELECT e.enumlabel FROM pg_enum e JOIN pg_type t ON t.oid=e.enumtypid JOIN pg_namespace n ON n.oid=t.typnamespace WHERE n.nspname='olympus' AND t.typname=$1 ORDER BY e.enumsortorder")
            .bind(name).fetch_all(&db.admin).await.unwrap();
        assert_eq!(labels, expected, "{name}");
    }
}

#[tokio::test]
async fn upgraded_database_keeps_rows() {
    let db = TestDb::upgraded_from(220).await;
    sqlx::query("INSERT INTO olympus.project (id,slug,name,created_at) VALUES ('00000000-0000-7000-8000-000000000001','upgrade','Upgrade','2026-01-01')")
        .execute(&db.admin).await.unwrap();
    sqlx::query("INSERT INTO olympus.task (id,project_id,task_key,title,created_at,updated_at) VALUES ('00000000-0000-7000-8000-000000000002','00000000-0000-7000-8000-000000000001','UP-1','Task','2026-01-01','2026-01-01')")
        .execute(&db.admin).await.unwrap();
    sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ('00000000-0000-7000-8000-000000000003','00000000-0000-7000-8000-000000000001','default',1,1,'{}',decode(repeat('00',32),'hex'),'system','2026-01-01')")
        .execute(&db.admin).await.unwrap();
    let before: Vec<String> = sqlx::query_scalar("SELECT row_to_json(t)::text FROM olympus.task t")
        .fetch_all(&db.admin)
        .await
        .unwrap();
    db.apply_remaining().await;
    let after: Vec<String> = sqlx::query_scalar("SELECT row_to_json(t)::text FROM olympus.task t")
        .fetch_all(&db.admin)
        .await
        .unwrap();
    assert_eq!(before, after);
    for table in ["project", "task", "workflow_revision"] {
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&db.app)
            .await
            .unwrap();
        assert_eq!(count, 1, "{table}");
    }
}

#[tokio::test]
async fn pool_never_exceeds_max() {
    use olympus_core::storage::{pool, settings::DbSettings};
    let db = TestDb::fresh().await;
    let url = db.url_for("olympus_app", &db.name);
    let mut settings =
        DbSettings::from_lookup(&|key| (key == "OLYMPUS_DATABASE_URL").then(|| url.clone()))
            .unwrap();
    settings.pool_max = 3;
    settings.acquire_timeout_ms = 300;
    db.app.close().await;
    let pool = pool::connect(&settings).await.unwrap();
    let _a = pool.acquire().await.unwrap();
    let _b = pool.acquire().await.unwrap();
    let _c = pool.acquire().await.unwrap();
    let start = std::time::Instant::now();
    assert!(matches!(
        pool.acquire().await,
        Err(sqlx::Error::PoolTimedOut)
    ));
    assert!((250..=2000).contains(&start.elapsed().as_millis()));
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity WHERE usename='olympus_app' AND datname=$1",
    )
    .bind(&db.name)
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert!(count <= 3, "{count} connections");
}

#[tokio::test]
async fn backup_role_is_read_only() {
    use olympus_core::storage::schema::{APPEND_ONLY_TABLES, MUTABLE_TABLES};
    let db = TestDb::fresh().await;
    let backup = sqlx::PgPool::connect(&db.url_for("olympus_backup", &db.name))
        .await
        .unwrap();
    for table in APPEND_ONLY_TABLES.iter().chain(MUTABLE_TABLES) {
        sqlx::query(&format!("SELECT * FROM olympus.{table} LIMIT 1"))
            .execute(&backup)
            .await
            .unwrap();
        let column = if *table == "audit_checkpoint" {
            "checkpoint_date"
        } else {
            "id"
        };
        for statement in [
            format!("INSERT INTO olympus.{table} DEFAULT VALUES"),
            format!("UPDATE olympus.{table} SET {column}={column}"),
            format!("DELETE FROM olympus.{table}"),
            format!("TRUNCATE olympus.{table}"),
        ] {
            let err = sqlx::query(&statement).execute(&backup).await.unwrap_err();
            assert_eq!(
                err.as_database_error().and_then(|e| e.code()).as_deref(),
                Some("42501"),
                "{statement}: {err}"
            );
        }
    }
    for statement in ["CREATE TABLE olympus.x(a int)", "CREATE SCHEMA backup_test"] {
        let err = sqlx::query(statement).execute(&backup).await.unwrap_err();
        assert_eq!(
            err.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501"),
            "{statement}: {err}"
        );
    }
    let pg_dump = std::env::var_os("OLYMPUS_TEST_PG_BIN_DIR").map_or_else(
        || std::path::PathBuf::from("pg_dump"),
        |dir| std::path::PathBuf::from(dir).join("pg_dump"),
    );
    let output = std::process::Command::new(pg_dump).arg("--schema-only").arg("--dbname").arg(db.url_for("olympus_backup", &db.name)).output().expect("pg_dump 18 not found: install PostgreSQL 18 client tools or set OLYMPUS_TEST_PG_BIN_DIR");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn neighbor_database_is_unreadable() {
    let db = TestDb::fresh().await;
    let neighbor = format!("neighbor_{}", db.name);
    sqlx::query(&format!("CREATE DATABASE {neighbor}"))
        .execute(&db.admin)
        .await
        .unwrap();
    let admin = sqlx::PgPool::connect(&db.url_for("postgres", &neighbor))
        .await
        .unwrap();
    sqlx::query("CREATE TABLE secret (value text)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query(&format!("REVOKE ALL ON DATABASE {neighbor} FROM PUBLIC"))
        .execute(&db.admin)
        .await
        .unwrap();
    let result = sqlx::PgPool::connect(&db.url_for("olympus_app", &neighbor)).await;
    let err = match result {
        Ok(pool) => sqlx::query("SELECT * FROM secret")
            .execute(&pool)
            .await
            .unwrap_err(),
        Err(err) => err,
    };
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );
    admin.close().await;
    sqlx::query(&format!("DROP DATABASE {neighbor} WITH (FORCE)"))
        .execute(&db.admin)
        .await
        .unwrap();
}
