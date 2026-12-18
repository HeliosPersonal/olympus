use super::StorageError;
use sqlx::PgPool;

pub struct RolePasswords {
    pub migrator: String,
    pub app: String,
    pub backup: String,
}

pub async fn ensure_roles(admin: &PgPool, passwords: &RolePasswords) -> Result<(), StorageError> {
    ensure_roles_inner(admin, passwords, None).await
}

#[cfg(feature = "testing")]
pub async fn ensure_fixture_roles(
    admin: &PgPool,
    passwords: &RolePasswords,
    token: &str,
) -> Result<(), StorageError> {
    ensure_roles_inner(admin, passwords, Some(token)).await
}

async fn ensure_roles_inner(
    admin: &PgPool,
    passwords: &RolePasswords,
    token: Option<&str>,
) -> Result<(), StorageError> {
    let mut tx = admin.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(1330403661)")
        .execute(&mut *tx)
        .await?;
    let marker = token.map(|t| format!("olympus-test-fixture:{t}"));
    if let Some(expected) = &marker {
        let actual: Option<String> = sqlx::query_scalar("SELECT shobj_description(oid, 'pg_database') FROM pg_database WHERE datname = current_database()")
            .fetch_one(&mut *tx).await?;
        if actual.as_deref() != Some(expected) {
            return Err(StorageError::InvalidInput(
                "test fixture database marker mismatch".into(),
            ));
        }
    }
    for (name, password, limit, extra) in [
        ("olympus_migrator", &passwords.migrator, 5, "INHERIT"),
        ("olympus_app", &passwords.app, 20, "NOINHERIT"),
        ("olympus_backup", &passwords.backup, 3, "NOINHERIT"),
    ] {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_roles WHERE rolname = $1)")
                .bind(name)
                .fetch_one(&mut *tx)
                .await?;
        if exists && let Some(expected) = &marker {
            let actual: Option<String> = sqlx::query_scalar(
                "SELECT shobj_description(oid, 'pg_authid') FROM pg_roles WHERE rolname = $1",
            )
            .bind(name)
            .fetch_one(&mut *tx)
            .await?;
            if actual.as_deref() != Some(expected) {
                return Err(StorageError::InvalidInput(format!(
                    "role {name} is not owned by this test fixture"
                )));
            }
        }
        if !exists {
            sqlx::query(&format!("CREATE ROLE {name}"))
                .execute(&mut *tx)
                .await?;
        }
        if name != "olympus_migrator" {
            let parents: Vec<String> = sqlx::query_scalar("SELECT parent.rolname FROM pg_auth_members m JOIN pg_roles parent ON parent.oid = m.roleid JOIN pg_roles member ON member.oid = m.member WHERE member.rolname = $1")
                .bind(name).fetch_all(&mut *tx).await?;
            for parent in parents {
                let quoted = format!("\"{}\"", parent.replace('"', "\"\""));
                sqlx::query(&format!("REVOKE {quoted} FROM {name}"))
                    .execute(&mut *tx)
                    .await?;
            }
        }
        if let Some(expected) = &marker {
            let literal = expected.replace('\'', "''");
            sqlx::query(&format!("COMMENT ON ROLE {name} IS '{literal}'"))
                .execute(&mut *tx)
                .await?;
        }
        let literal = password.replace('\'', "''");
        sqlx::query(&format!("ALTER ROLE {name} LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS {extra} CONNECTION LIMIT {limit} PASSWORD '{literal}'")).execute(&mut *tx).await?;
        sqlx::query(&format!("ALTER ROLE {name} SET search_path = olympus"))
            .execute(&mut *tx)
            .await?;
    }
    for (key, value) in [
        ("statement_timeout", "15s"),
        ("lock_timeout", "3s"),
        ("idle_in_transaction_session_timeout", "30s"),
    ] {
        sqlx::query(&format!("ALTER ROLE olympus_app SET {key} = '{value}'"))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn bootstrap_database(admin: &PgPool, database: &str) -> Result<(), StorageError> {
    let current: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(admin)
        .await?;
    if current != database {
        return Err(StorageError::InvalidInput(
            "admin pool must connect to target database".into(),
        ));
    }
    let owner: Option<String> = sqlx::query_scalar("SELECT r.rolname FROM pg_namespace n JOIN pg_roles r ON r.oid = n.nspowner WHERE n.nspname = 'olympus'")
        .fetch_optional(admin).await?;
    if owner
        .as_deref()
        .is_some_and(|owner| owner != "olympus_migrator")
    {
        return Err(StorageError::InvalidInput(
            "existing olympus schema is not owned by olympus_migrator".into(),
        ));
    }
    let quoted = format!("\"{}\"", database.replace('"', "\"\""));
    for statement in [
        "CREATE SCHEMA IF NOT EXISTS olympus AUTHORIZATION olympus_migrator".to_owned(),
        format!("REVOKE ALL ON DATABASE {quoted} FROM PUBLIC"),
        format!(
            "GRANT CONNECT ON DATABASE {quoted} TO olympus_app, olympus_migrator, olympus_backup"
        ),
        "GRANT USAGE ON SCHEMA olympus TO olympus_app, olympus_backup".to_owned(),
        "REVOKE CREATE ON SCHEMA public FROM PUBLIC".to_owned(),
    ] {
        sqlx::query(&statement).execute(admin).await?;
    }
    Ok(())
}
