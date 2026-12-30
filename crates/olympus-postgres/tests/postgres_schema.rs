// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
use olympus_testkit::TestDb;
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
    let table_groups: &[(i64, &[&str])] = &[
        (210, &["project", "task", "workflow_revision"]),
        (220, &["run", "step", "attempt"]),
        (230, &["execution_history", "approval"]),
        (231, &["audit_event", "audit_checkpoint"]),
        (3700, &["candidate_merge"]),
    ];
    for table in table_groups
        .iter()
        .filter(|(version, _)| actual.contains(version))
        .flat_map(|(_, tables)| tables.iter())
    {
        let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
            .bind(format!("olympus.{table}"))
            .fetch_one(&db.admin)
            .await
            .unwrap();
        assert!(exists, "missing table {table}");
    }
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
    let backup_limit: i32 =
        sqlx::query_scalar("SELECT rolconnlimit FROM pg_roles WHERE rolname = 'olympus_backup'")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(backup_limit, 3);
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
    use olympus_postgres::{storage::schema::APPEND_ONLY_TABLES, storage::schema::MUTABLE_TABLES};
    let db = TestDb::fresh().await;
    for table in MUTABLE_TABLES.iter().chain(APPEND_ONLY_TABLES) {
        // Installation-wide identity and delivery records are not project-scoped.
        if [
            "project",
            "audit_checkpoint",
            "audit_event",
            "member",
            "session",
            "login_attempt",
            "webhook_delivery",
            "capacity",
            "orchestrator_instance",
            "capability_catalogue",
            "telegram_link_code",
            "telegram_binding",
            "telegram_channel_state",
            "outbox",
            "telegram_message",
            "telegram_update",
            "owner_preference",
            "owner_pause",
            "bot_action",
        ]
        .contains(table)
        {
            continue;
        }
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema = 'olympus' AND table_name = $1 AND column_name = 'project_id' AND data_type = 'uuid' AND is_nullable = 'NO'")
            .bind(table).fetch_one(&db.admin).await.unwrap();
        assert_eq!(count, 1, "{table}");
    }
    for table in [
        "role_profile_revision",
        "attempt_pin",
        "attempt_client_record",
        "capability_catalogue",
        "pricing_revision",
        "job_charge",
        "attempt_usage",
    ] {
        assert!(
            APPEND_ONLY_TABLES.contains(&table),
            "{table} is append-only"
        );
    }
    for table in ["capacity", "orchestrator_instance"] {
        assert!(MUTABLE_TABLES.contains(&table), "{table} is mutable");
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema = 'olympus' AND table_name = $1 AND column_name = 'project_id'")
            .bind(table).fetch_one(&db.admin).await.unwrap();
        assert_eq!(count, 0, "{table} is installation-wide");
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema = 'olympus' AND column_name LIKE '%workspace%'")
        .fetch_one(&db.admin).await.unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn grants_matrix_is_classified() {
    use olympus_postgres::{storage::schema::APPEND_ONLY_TABLES, storage::schema::MUTABLE_TABLES};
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
    use olympus_postgres::storage::schema::APPEND_ONLY_TABLES;
    let db = TestDb::fresh().await;
    for table in APPEND_ONLY_TABLES {
        let column: String = sqlx::query_scalar("SELECT quote_ident(a.attname) FROM pg_attribute a JOIN pg_class c ON c.oid=a.attrelid JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='olympus' AND c.relname=$1 AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum LIMIT 1")
            .bind(table).fetch_one(&db.admin).await.expect("find a real table column");
        for statement in [
            format!("UPDATE olympus.{table} SET {column} = {column}"),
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
    let owner: String = sqlx::query_scalar("SELECT r.rolname FROM pg_namespace n JOIN pg_roles r ON r.oid=n.nspowner WHERE n.nspname='olympus'").fetch_one(&db.admin).await.unwrap();
    assert_eq!(owner, "olympus_migrator");
    let wrong: Vec<String> = sqlx::query_scalar("SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace JOIN pg_roles r ON r.oid=c.relowner WHERE n.nspname='olympus' AND r.rolname <> 'olympus_migrator'")
        .fetch_all(&db.admin).await.unwrap();
    assert!(wrong.is_empty(), "wrong owners: {wrong:?}");
    let wrong_functions: Vec<String> = sqlx::query_scalar("SELECT p.proname FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace JOIN pg_roles r ON r.oid=p.proowner WHERE n.nspname='olympus' AND r.rolname <> 'olympus_migrator'").fetch_all(&db.admin).await.unwrap();
    assert!(
        wrong_functions.is_empty(),
        "wrong function owners: {wrong_functions:?}"
    );
    let wrong_types: Vec<String> = sqlx::query_scalar("SELECT t.typname FROM pg_type t JOIN pg_namespace n ON n.oid=t.typnamespace JOIN pg_roles r ON r.oid=t.typowner WHERE n.nspname='olympus' AND t.typtype='e' AND r.rolname <> 'olympus_migrator'").fetch_all(&db.admin).await.unwrap();
    assert!(wrong_types.is_empty(), "wrong enum owners: {wrong_types:?}");
}

async fn seed_audit(db: &TestDb) {
    for _ in 0..10 {
        sqlx::query("INSERT INTO olympus.audit_event (id, actor, event_name, schema_version, payload, occurred_at) VALUES (gen_random_uuid(), 'system', 'audit.event.created', 1, '{}', '2026-01-01T00:00:00Z')")
            .execute(&db.app).await.expect("seed audit event");
    }
}

#[tokio::test]
async fn audit_chain_links_rows() {
    let db = TestDb::fresh().await;
    sqlx::query("INSERT INTO olympus.audit_event (id, actor, event_name, schema_version, payload, occurred_at, prev_hash, row_hash) VALUES (gen_random_uuid(), 'system', 'audit.event.created', 1, '{}', '2026-01-01T00:00:00Z', decode(repeat('ff',32),'hex'), decode(repeat('ff',32),'hex'))").execute(&db.app).await.unwrap();
    for _ in 0..9 {
        sqlx::query("INSERT INTO olympus.audit_event (id, actor, event_name, schema_version, payload, occurred_at) VALUES (gen_random_uuid(), 'system', 'audit.event.created', 1, '{}', '2026-01-01T00:00:00Z')").execute(&db.app).await.unwrap();
    }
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
        assert_ne!(previous, vec![255_u8; 32]);
    }
}

#[tokio::test]
async fn audit_checkpoint_verifies() {
    use olympus_postgres::{storage::audit, storage::audit::AuditVerification};
    use olympus_testkit::ManualClock;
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
    use olympus_postgres::{
        storage::audit, storage::audit::AuditFailure, storage::audit::AuditVerification,
    };
    use olympus_testkit::ManualClock;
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
    use olympus_postgres::{
        storage::audit, storage::audit::AuditFailure, storage::audit::AuditVerification,
    };
    use olympus_testkit::ManualClock;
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
    use olympus_postgres::{
        storage::audit, storage::audit::AuditFailure, storage::audit::AuditVerification,
    };
    use olympus_testkit::ManualClock;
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
async fn enum_labels_match_rust_enums() {
    use olympus_domain::{
        domain::status::ApprovalDecision, domain::status::AttemptStatus, domain::status::NodeKind,
        domain::status::RunStatus, domain::status::StepStatus,
    };
    let db = TestDb::fresh().await;
    fn labels<T: std::fmt::Debug>(values: &[T]) -> Vec<String> {
        values
            .iter()
            .map(|value| format!("{value:?}").to_lowercase())
            .collect()
    }
    let rust_enums = [
        (
            "approval_decision",
            labels(&[ApprovalDecision::Approved, ApprovalDecision::Rejected]),
        ),
        (
            "node_kind",
            labels(&[
                NodeKind::Agent,
                NodeKind::Llm,
                NodeKind::Gate,
                NodeKind::Human,
                NodeKind::Wait,
                NodeKind::Join,
                NodeKind::Operation,
            ]),
        ),
        (
            "run_status",
            labels(&[
                RunStatus::Running,
                RunStatus::Blocked,
                RunStatus::Cancelling,
                RunStatus::Succeeded,
                RunStatus::Failed,
                RunStatus::Cancelled,
            ]),
        ),
        (
            "step_status",
            labels(&[
                StepStatus::Pending,
                StepStatus::Ready,
                StepStatus::Claimed,
                StepStatus::Waiting,
                StepStatus::Succeeded,
                StepStatus::Failed,
                StepStatus::Rejected,
                StepStatus::Blocked,
                StepStatus::Cancelled,
            ]),
        ),
        (
            "attempt_status",
            labels(&[
                AttemptStatus::Started,
                AttemptStatus::Suspended,
                AttemptStatus::Succeeded,
                AttemptStatus::Failed,
                AttemptStatus::Abandoned,
                AttemptStatus::Cancelled,
            ]),
        ),
    ];
    for (name, expected) in rust_enums {
        let actual: Vec<String> = sqlx::query_scalar("SELECT e.enumlabel FROM pg_enum e JOIN pg_type t ON t.oid=e.enumtypid JOIN pg_namespace n ON n.oid=t.typnamespace WHERE n.nspname='olympus' AND t.typname=$1 ORDER BY e.enumsortorder").bind(name).fetch_all(&db.admin).await.unwrap();
        assert_eq!(actual, expected, "{name}");
    }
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
    let mut before = Vec::new();
    for table in ["project", "task", "workflow_revision"] {
        let rows: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT (to_jsonb(t) - ARRAY['lifecycle','priority','queue_position','cancelled_at','budget_usd_micros'])::text FROM olympus.{table} t ORDER BY id"
        ))
        .fetch_all(&db.admin)
        .await
        .unwrap();
        before.push(rows);
    }
    db.apply_remaining().await;
    let mut after = Vec::new();
    for table in ["project", "task", "workflow_revision"] {
        let rows: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT (to_jsonb(t) - ARRAY['lifecycle','priority','queue_position','cancelled_at','budget_usd_micros'])::text FROM olympus.{table} t ORDER BY id"
        ))
        .fetch_all(&db.admin)
        .await
        .unwrap();
        after.push(rows);
    }
    assert_eq!(before, after);
    for (table, expected) in [
        ("project", vec!["INSERT", "SELECT", "UPDATE"]),
        ("task", vec!["INSERT", "SELECT", "UPDATE"]),
        ("workflow_revision", vec!["INSERT", "SELECT"]),
    ] {
        let privileges: Vec<String> = sqlx::query_scalar("SELECT privilege_type FROM information_schema.role_table_grants WHERE table_schema='olympus' AND table_name=$1 AND grantee='olympus_app' ORDER BY privilege_type").bind(table).fetch_all(&db.admin).await.unwrap();
        assert_eq!(privileges, expected, "{table}");
    }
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
    use olympus_postgres::{storage::pool, storage::settings::DbSettings};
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
    use olympus_postgres::{storage::schema::APPEND_ONLY_TABLES, storage::schema::MUTABLE_TABLES};
    let db = TestDb::fresh().await;
    let backup = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&db.url_for("olympus_backup", &db.name))
        .await
        .unwrap();
    for table in APPEND_ONLY_TABLES.iter().chain(MUTABLE_TABLES) {
        sqlx::query(&format!("SELECT * FROM olympus.{table} LIMIT 1"))
            .execute(&backup)
            .await
            .unwrap();
        let column: String = sqlx::query_scalar("SELECT quote_ident(a.attname) FROM pg_attribute a JOIN pg_class c ON c.oid=a.attrelid JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='olympus' AND c.relname=$1 AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum LIMIT 1")
            .bind(table).fetch_one(&db.admin).await.expect("find a real table column");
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
    backup.close().await;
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
    sqlx::query("CREATE TABLE public.secret (value text)")
        .execute(&admin)
        .await
        .unwrap();
    let result = sqlx::PgPool::connect(&db.url_for("olympus_app", &neighbor)).await;
    let err = match result {
        Ok(pool) => sqlx::query("SELECT * FROM public.secret")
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
#[tokio::test]
async fn backup_restore_parity() {
    use olympus_postgres::{
        storage::audit, storage::audit::AuditVerification, storage::roles,
        storage::schema::APPEND_ONLY_TABLES, storage::schema::MUTABLE_TABLES,
    };
    use olympus_testkit::ManualClock;
    let db = TestDb::fresh().await;
    sqlx::raw_sql(r#"
      INSERT INTO olympus.project (id,slug,name,created_at) VALUES ('00000000-0000-7000-8000-000000000001','fixture','Fixture',now());
      INSERT INTO olympus.task (id,project_id,task_key,title,created_at,updated_at)
      SELECT ('00000000-0000-7000-8001-' || lpad(i::text,12,'0'))::uuid,'00000000-0000-7000-8000-000000000001','T-'||i,'Task',now(),now() FROM generate_series(1,3) i;
      INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at)
      SELECT ('00000000-0000-7000-8002-' || lpad(i::text,12,'0'))::uuid,'00000000-0000-7000-8000-000000000001','flow',i,1,'{}',decode(repeat('00',32),'hex'),'system',now() FROM generate_series(1,3) i;
      INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at)
      SELECT ('00000000-0000-7000-8003-' || lpad(i::text,12,'0'))::uuid,'00000000-0000-7000-8000-000000000001','00000000-0000-7000-8001-000000000001',1,'{}','00000000-0000-7000-8002-000000000001',repeat('a',40),'{}','{}','{}',1,(CASE WHEN i=1 THEN 'running' ELSE 'succeeded' END)::olympus.run_status,'system',now(),now() FROM generate_series(1,5) i;
      INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,available_at,created_at,updated_at)
      SELECT ('00000000-0000-7000-8004-' || lpad(i::text,12,'0'))::uuid,'00000000-0000-7000-8000-000000000001',('00000000-0000-7000-8003-' || lpad(((i-1)/5+1)::text,12,'0'))::uuid,'node_'||i,'agent','ready',now(),now(),now() FROM generate_series(1,25) i;
      INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,actor,occurred_at)
      SELECT gen_random_uuid(),'00000000-0000-7000-8000-000000000001','00000000-0000-7000-8003-000000000001','run.state.changed',1,'system',now() FROM generate_series(1,60);
    "#).execute(&db.admin).await.unwrap();
    seed_audit(&db).await;
    for (table, expected) in [
        ("task", 3_i64),
        ("workflow_revision", 3),
        ("run", 5),
        ("step", 25),
        ("execution_history", 60),
        ("audit_event", 10),
    ] {
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&db.admin)
            .await
            .unwrap();
        assert_eq!(count, expected, "{table}");
    }
    let checkpoint = audit::write_checkpoint(&db.app, &ManualClock::new(chrono::Utc::now()))
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("backup.dump");
    let bin = |name| {
        std::env::var_os("OLYMPUS_TEST_PG_BIN_DIR").map_or_else(
            || std::path::PathBuf::from(name),
            |dir| std::path::PathBuf::from(dir).join(name),
        )
    };
    let output = std::process::Command::new(bin("pg_dump")).arg("--format=custom").arg("--file").arg(&file).arg(db.url_for("postgres", &db.name)).output().expect("pg_dump 18 not found: install PostgreSQL 18 client tools or set OLYMPUS_TEST_PG_BIN_DIR");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let target = format!("restore_{}", db.name);
    sqlx::query(&format!("CREATE DATABASE {target}"))
        .execute(&db.admin)
        .await
        .unwrap();
    let url = db.url_for("postgres", &target);
    let output = std::process::Command::new(bin("pg_restore"))
        .arg("--exit-on-error")
        .arg(format!("--dbname={url}"))
        .arg(&file)
        .output()
        .expect("pg_restore 18 not found");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let restored = sqlx::PgPool::connect(&url).await.unwrap();
    roles::bootstrap_database(&restored, &target).await.unwrap();
    for table in ["task", "workflow_revision", "run", "execution_history"] {
        let q = format!(
            "SELECT count(*), md5(string_agg(row_to_json(t)::text, ',' ORDER BY id)) FROM olympus.{table} t"
        );
        let source: (i64, Option<String>) = sqlx::query_as(&q).fetch_one(&db.admin).await.unwrap();
        let target_rows: (i64, Option<String>) =
            sqlx::query_as(&q).fetch_one(&restored).await.unwrap();
        assert_eq!(source, target_rows, "{table}");
    }
    assert!(matches!(
        audit::verify(&restored, checkpoint.checkpoint_date)
            .await
            .unwrap(),
        AuditVerification::Ok { rows: 10, .. }
    ));
    let tables: Vec<String> = sqlx::query_scalar("SELECT table_name FROM information_schema.tables WHERE table_schema='olympus' AND table_type='BASE TABLE' AND table_name <> '_sqlx_migrations' ORDER BY table_name").fetch_all(&restored).await.unwrap();
    for table in &tables {
        let append = APPEND_ONLY_TABLES.contains(&table.as_str());
        assert_ne!(append, MUTABLE_TABLES.contains(&table.as_str()), "{table}");
        for (role, expected) in [
            (
                "olympus_app",
                if append {
                    vec!["INSERT", "SELECT"]
                } else {
                    vec!["INSERT", "SELECT", "UPDATE"]
                },
            ),
            ("olympus_backup", vec!["SELECT"]),
        ] {
            let actual: Vec<String> = sqlx::query_scalar("SELECT privilege_type FROM information_schema.role_table_grants WHERE table_schema='olympus' AND table_name=$1 AND grantee=$2 ORDER BY privilege_type").bind(table).bind(role).fetch_all(&restored).await.unwrap();
            assert_eq!(actual, expected, "{table} {role}");
        }
    }
    for table in APPEND_ONLY_TABLES.iter().chain(MUTABLE_TABLES) {
        assert!(tables.iter().any(|t| t == table));
    }
    restored.close().await;
    sqlx::query(&format!("DROP DATABASE {target} WITH (FORCE)"))
        .execute(&db.admin)
        .await
        .unwrap();
}
// Add to postgres_schema.rs; requires the T2 migrations and TestDb.
async fn seed_scoped_rows(db: &TestDb) {
    for (p, t, w, r, s, a) in [(1, 11, 21, 31, 41, 51), (2, 12, 22, 32, 42, 52)] {
        let id = |n: i32| format!("00000000-0000-7000-8000-{n:012}");
        let statements = [
            format!(
                "INSERT INTO olympus.project (id,slug,name,created_at) VALUES ('{}','p{p}','P',now())",
                id(p)
            ),
            format!(
                "INSERT INTO olympus.task (id,project_id,task_key,title,created_at,updated_at) VALUES ('{}','{}','T','T',now(),now())",
                id(t),
                id(p)
            ),
            format!(
                "INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ('{}','{}','default',1,1,'{{}}',decode(repeat('00',32),'hex'),'system',now())",
                id(w),
                id(p)
            ),
            format!(
                "INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) VALUES ('{}','{}','{}',1,'{{}}','{}',repeat('a',40),'{{}}','{{}}','{{}}',1,'running','system',now(),now())",
                id(r),
                id(p),
                id(t),
                id(w)
            ),
            format!(
                "INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,available_at,created_at,updated_at) VALUES ('{}','{}','{}','node','agent','pending',now(),now(),now())",
                id(s),
                id(p),
                id(r)
            ),
            format!(
                "INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at) VALUES ('{}','{}','{}','{}',1,0,1,'worker','started',now())",
                id(a),
                id(p),
                id(r),
                id(s)
            ),
        ];
        for statement in statements {
            sqlx::query(&statement)
                .execute(&db.admin)
                .await
                .expect("seed scoped fixture row");
        }
    }
}

#[tokio::test]
async fn cross_project_foreign_keys_are_rejected() {
    let db = TestDb::fresh().await;
    seed_scoped_rows(&db).await;
    let id = |n: i32| format!("00000000-0000-7000-8000-{n:012}");
    let (p, t, w, r, s, a) = (id(1), id(11), id(21), id(31), id(41), id(51));
    let bad_run = |task: &str, workflow: &str| {
        format!(
            "INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) VALUES (gen_random_uuid(),'{p}','{task}',1,'{{}}','{workflow}',repeat('a',40),'{{}}','{{}}','{{}}',1,'succeeded','system',now(),now())"
        )
    };
    let statements = [
        bad_run(&id(12), &w),
        bad_run(&t, &id(22)),
        format!(
            "INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at) VALUES (gen_random_uuid(),'{p}','{}','{s}',2,0,2,'worker','started',now())",
            id(32)
        ),
        format!(
            "INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,actor,occurred_at) VALUES (gen_random_uuid(),'{p}','{r}','{}','workflow.step.ready',1,'system',now())",
            id(42)
        ),
        format!(
            "INSERT INTO olympus.execution_history (id,project_id,run_id,attempt_id,event_name,schema_version,actor,occurred_at) VALUES (gen_random_uuid(),'{p}','{r}','{}','workflow.step.ready',1,'system',now())",
            id(52)
        ),
        format!(
            "INSERT INTO olympus.approval (id,project_id,run_id,step_id,node_key,decision,subject,decided_by,decided_at) VALUES (gen_random_uuid(),'{p}','{r}','{}','node','approved','{{}}','owner',now())",
            id(42)
        ),
    ];
    let _ = a;
    for statement in statements {
        let error = sqlx::query(&statement)
            .execute(&db.admin)
            .await
            .unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23503"),
            "{statement}: {error}"
        );
    }
}

fn history_event(name: &'static str) -> olympus_postgres::storage::history::NewHistory {
    use olympus_domain::{domain::actor::Actor, ids::ProjectId, ids::RunId};
    olympus_postgres::storage::history::NewHistory {
        project_id: ProjectId(
            "00000000-0000-7000-8000-000000000001"
                .parse()
                .expect("valid fixture project UUID"),
        ),
        run_id: RunId(
            "00000000-0000-7000-8000-000000000031"
                .parse()
                .expect("valid fixture run UUID"),
        ),
        step_id: None,
        attempt_id: None,
        event_name: name,
        from_status: None,
        to_status: None,
        cause: None,
        actor: Actor::System,
        payload: serde_json::json!({}),
        occurred_at: chrono::Utc::now(),
    }
}

#[tokio::test]
async fn history_event_names_are_checked() {
    use olympus_postgres::{storage::StorageError, storage::history};
    let db = TestDb::fresh().await;
    seed_scoped_rows(&db).await;
    let mut conn = db.app.acquire().await.unwrap();
    let error = history::append(&mut conn, &history_event("invalid-name"))
        .await
        .unwrap_err();
    match error {
        StorageError::Database(error) => assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23514")
        ),
        other => panic!("expected database check violation, got {other:?}"),
    }
}

#[tokio::test]
async fn history_seq_increases() {
    use olympus_postgres::storage::history;
    let db = TestDb::fresh().await;
    seed_scoped_rows(&db).await;
    let mut conn = db.app.acquire().await.unwrap();
    let first = history::append(&mut conn, &history_event("workflow.run.created"))
        .await
        .unwrap();
    let second = history::append(&mut conn, &history_event("workflow.run.started"))
        .await
        .unwrap();
    assert!(
        second > first,
        "history sequence did not increase: {first}, {second}"
    );
}
#[tokio::test]
async fn forbid_mutation_blocks_even_the_owner() {
    let db = TestDb::fresh().await;
    for statement in [
        "INSERT INTO olympus.project (id,slug,name,created_at) VALUES ('00000000-0000-7000-8000-000000000001','audit-test','Audit','2026-01-01')",
        "INSERT INTO olympus.task (id,project_id,task_key,title,created_at,updated_at) VALUES ('00000000-0000-7000-8000-000000000002','00000000-0000-7000-8000-000000000001','A-1','Task','2026-01-01','2026-01-01')",
        "INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ('00000000-0000-7000-8000-000000000003','00000000-0000-7000-8000-000000000001','default',1,1,'{}',decode(repeat('00',32),'hex'),'system','2026-01-01')",
        "INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) VALUES ('00000000-0000-7000-8000-000000000004','00000000-0000-7000-8000-000000000001','00000000-0000-7000-8000-000000000002',1,'{}','00000000-0000-7000-8000-000000000003',repeat('a',40),'{}','{}','{}',1,'running','system','2026-01-01','2026-01-01')",
        "INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,actor,occurred_at) VALUES ('00000000-0000-7000-8000-000000000005','00000000-0000-7000-8000-000000000001','00000000-0000-7000-8000-000000000004','run.state.created',1,'system','2026-01-01')",
    ] {
        sqlx::query(statement).execute(&db.migrator).await.unwrap();
    }
    for statement in [
        "UPDATE olympus.execution_history SET actor='changed'",
        "DELETE FROM olympus.execution_history",
    ] {
        let error = sqlx::query(statement)
            .execute(&db.migrator)
            .await
            .unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("55000"),
            "{statement}: {error}"
        );
    }
}

#[tokio::test]
async fn appended_row_hash_rewrite_fails_checkpoint() {
    use olympus_postgres::{
        storage::audit, storage::audit::AuditFailure, storage::audit::AuditVerification,
    };
    use olympus_testkit::ManualClock;
    let db = TestDb::fresh().await;
    seed_audit(&db).await;
    let checkpoint = audit::write_checkpoint(&db.app, &ManualClock::new(chrono::Utc::now()))
        .await
        .unwrap();
    sqlx::query("ALTER TABLE olympus.audit_event DISABLE TRIGGER USER")
        .execute(&db.admin)
        .await
        .unwrap();
    let rows = sqlx::query("SELECT seq FROM olympus.audit_event ORDER BY seq")
        .fetch_all(&db.admin)
        .await
        .unwrap();
    let mut previous = vec![0_u8; 32];
    for row in rows {
        let seq: i64 = row.get("seq");
        previous = sqlx::query_scalar("UPDATE olympus.audit_event SET payload = jsonb_set(payload, '{rewritten}', 'true'), prev_hash = $1, row_hash = olympus.audit_hash($1, seq, id, project_id, actor, event_name, schema_version, jsonb_set(payload, '{rewritten}', 'true'), occurred_at) WHERE seq = $2 RETURNING row_hash")
            .bind(&previous).bind(seq).fetch_one(&db.admin).await.unwrap();
    }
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
async fn bootstrap_rejects_wrong_schema_owner() {
    use olympus_postgres::{storage::StorageError, storage::roles};
    let db = TestDb::fresh().await;
    sqlx::query("ALTER SCHEMA olympus OWNER TO postgres")
        .execute(&db.admin)
        .await
        .unwrap();
    let err = roles::bootstrap_database(&db.admin, &db.name)
        .await
        .unwrap_err();
    assert!(matches!(err, StorageError::InvalidInput(_)), "{err:?}");
    let owner: String = sqlx::query_scalar("SELECT r.rolname FROM pg_namespace n JOIN pg_roles r ON r.oid=n.nspowner WHERE n.nspname='olympus'").fetch_one(&db.admin).await.unwrap();
    assert_eq!(owner, "postgres");
}

#[test]
fn fixture_rejects_nonlocal_database_urls() {
    use olympus_testkit::{HarnessError, database_url_from};
    for url in [
        "postgres://postgres@production.example.com/postgres",
        "postgres://postgres@192.0.2.1/postgres",
    ] {
        assert!(
            matches!(
                database_url_from(Some(url)),
                Err(HarnessError::NonLocal { .. })
            ),
            "{url}"
        );
    }
}

#[tokio::test]
async fn fixture_guard_rejects_missing_and_wrong_tokens_and_unowned_roles() {
    use olympus_postgres::{storage::StorageError, storage::roles, storage::roles::RolePasswords};
    let db = TestDb::fresh().await;
    let passwords = RolePasswords {
        migrator: "unchanged".into(),
        app: "unchanged".into(),
        backup: "unchanged".into(),
    };
    let before: Vec<(String, Option<String>)> = sqlx::query_as("SELECT rolname, shobj_description(oid, 'pg_authid') FROM pg_roles WHERE rolname IN ('olympus_migrator','olympus_app','olympus_backup') ORDER BY rolname").fetch_all(&db.admin).await.unwrap();
    for token in ["", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"] {
        let err = roles::ensure_fixture_roles(&db.admin, &passwords, token)
            .await
            .unwrap_err();
        assert!(matches!(err, StorageError::InvalidInput(_)), "{err:?}");
    }
    let actual_token = std::env::var("OLYMPUS_TEST_FIXTURE_TOKEN").unwrap();
    let token = if actual_token == "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" {
        "cccccccccccccccccccccccccccccccc"
    } else {
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    };
    sqlx::query(&format!(
        "COMMENT ON DATABASE \"{}\" IS 'olympus-test-fixture:{token}'",
        db.name
    ))
    .execute(&db.admin)
    .await
    .unwrap();
    let err = roles::ensure_fixture_roles(&db.admin, &passwords, token)
        .await
        .unwrap_err();
    assert!(matches!(err, StorageError::InvalidInput(_)), "{err:?}");
    let after: Vec<(String, Option<String>)> = sqlx::query_as("SELECT rolname, shobj_description(oid, 'pg_authid') FROM pg_roles WHERE rolname IN ('olympus_migrator','olympus_app','olympus_backup') ORDER BY rolname").fetch_all(&db.admin).await.unwrap();
    assert_eq!(before, after);
}

#[tokio::test]
async fn artifact_table_is_append_only_and_references_receipts() {
    use olympus_postgres::storage::schema::APPEND_ONLY_TABLES;
    assert!(APPEND_ONLY_TABLES.contains(&"artifact"));
    let db = TestDb::fresh().await;
    let exists: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.tables WHERE table_schema = 'olympus' AND table_name = 'artifact'")
        .fetch_one(&db.admin).await.unwrap();
    assert_eq!(exists, 1);
    let fk: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.table_constraints WHERE table_schema = 'olympus' AND table_name = 'step_receipt_artifact' AND constraint_type = 'FOREIGN KEY' AND constraint_name IN (SELECT constraint_name FROM information_schema.constraint_column_usage WHERE table_schema = 'olympus' AND table_name = 'artifact')")
        .fetch_one(&db.admin).await.unwrap();
    assert_eq!(fk, 1);
}

/// Parking and reservation read the newest Job of a step.
#[tokio::test]
async fn jobs_are_indexed_by_step_and_creation() {
    let db = TestDb::fresh().await;
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname='olympus' \
         AND tablename='agent_job' AND indexdef LIKE '%(step_id, created_at)' )",
    )
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert!(found, "missing index on agent_job (step_id, created_at)");
}
