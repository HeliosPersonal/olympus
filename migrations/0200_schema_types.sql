CREATE TYPE olympus.node_kind AS ENUM ('agent','llm','gate','human','wait','join','operation');
CREATE TYPE olympus.run_status AS ENUM ('running','blocked','cancelling','succeeded','failed','cancelled');
CREATE TYPE olympus.step_status AS ENUM ('pending','ready','claimed','waiting','succeeded','failed','rejected','blocked','cancelled');
CREATE TYPE olympus.attempt_status AS ENUM ('started','suspended','succeeded','failed','abandoned','cancelled');
CREATE TYPE olympus.approval_decision AS ENUM ('approved','rejected');
CREATE FUNCTION olympus.forbid_mutation() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'olympus: table % is append-only', TG_TABLE_NAME USING ERRCODE = '55000'; END $$;
ALTER DEFAULT PRIVILEGES IN SCHEMA olympus GRANT SELECT ON TABLES TO olympus_backup;
ALTER DEFAULT PRIVILEGES IN SCHEMA olympus GRANT SELECT ON SEQUENCES TO olympus_backup;

GRANT SELECT ON olympus._sqlx_migrations TO olympus_backup;
