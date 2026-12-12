import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";

const pairs = [
  ["project-onboarding", "01_create_onboarding_records"],
  ["durable-execution", "01_create_execution_records"],
  ["staging-evidence", "01_create_staging_evidence"],
  ["production-promotion", "01_create_production_promotion_records"],
  ["project-provisioning", "01_create_provisioning_records"],
  ["incident-triage", "01_create_operational_incidents"],
];

function migrate(db, direction) {
  const orderedPairs = direction === "up" ? pairs : [...pairs].reverse();
  for (const [feature, stem] of orderedPairs) {
    const file = new URL(`../docs/features/${feature}/migrations/${stem}.${direction}.sql`, import.meta.url);
    db.exec("BEGIN IMMEDIATE");
    try {
      db.exec(readFileSync(file, "utf8"));
      db.exec("COMMIT");
    } catch (error) {
      db.exec("ROLLBACK");
      throw error;
    }
  }
}

function schema(db) {
  return db.prepare("SELECT name, sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY name").all();
}

function checkRoundTrip(db) {
  const before = schema(db);
  migrate(db, "up");
  const tables = new Set(schema(db).map(({ name }) => name));
  for (const table of ["runs", "staging_evidence", "production_claims", "onboarding_previews", "provision_plans", "operational_incidents"]) {
    assert.ok(tables.has(table), `missing migrated table ${table}`);
  }
  assert.deepEqual(db.prepare("PRAGMA foreign_key_check").all(), []);
  migrate(db, "down");
  assert.deepEqual(schema(db), before);
  migrate(db, "up");
  assert.deepEqual(db.prepare("PRAGMA foreign_key_check").all(), []);
  migrate(db, "down");
  assert.deepEqual(schema(db), before);
}

test("all staged pairs apply, revert, and reapply on a fresh SQLite database", (t) => {
  const db = new DatabaseSync(":memory:");
  t.after(() => db.close());
  checkRoundTrip(db);
});

test("applying and reverting staged pairs preserves representative portal data", (t) => {
  const db = new DatabaseSync(":memory:");
  t.after(() => db.close());
  db.exec(`
    CREATE TABLE workspaces (id TEXT PRIMARY KEY, rev INTEGER, data TEXT);
    CREATE TABLE telemetry (space TEXT, project TEXT, slot INTEGER, count INTEGER, seen INTEGER, PRIMARY KEY (space, project, slot));
    INSERT INTO workspaces VALUES ('local', 7, '{"projects":["constant-learning"]}');
    INSERT INTO telemetry VALUES ('local', 'constant-learning', 5, 1, 123);
  `);
  const originalWorkspaces = db.prepare("SELECT * FROM workspaces").all();
  const originalTelemetry = db.prepare("SELECT * FROM telemetry").all();
  checkRoundTrip(db);
  assert.deepEqual(db.prepare("SELECT * FROM workspaces").all(), originalWorkspaces);
  assert.deepEqual(db.prepare("SELECT * FROM telemetry").all(), originalTelemetry);
});

test("the staged schemas enforce task identity, sample correlation, and exact single-use claims", (t) => {
  const db = new DatabaseSync(":memory:");
  t.after(() => db.close());
  migrate(db, "up");
  db.exec(`
    INSERT INTO runs VALUES ('run', 'ws', 'task', 'app', 'v1', '{}', 'base-sha', 'staging', 'start-op', 'owner', 1);
    INSERT INTO runs VALUES ('other-run', 'other-ws', 'task', 'other-app', 'v1', '{}', 'base-sha', 'staging', 'start-op', 'owner', 1);
  `);
  assert.throws(() => db.exec("INSERT INTO runs VALUES ('duplicate-run', 'ws', 'task', 'app', 'v2', '{}', 'other-sha', 'staging', 'start-op', 'owner', 2)"), /UNIQUE constraint/);
  assert.throws(() => db.exec("INSERT INTO delivery_intents VALUES ('bad-intent', 'run', 'stage-op', 'other-app', 'staging', 'app-stage', 'v1', 'candidate-sha', 'digest', 'want-sha', 'workflow', 'observing')"), /FOREIGN KEY constraint/);
  db.exec(`
    INSERT INTO delivery_intents VALUES ('intent', 'run', 'stage-op', 'app', 'staging', 'app-stage', 'v1', 'candidate-sha', 'digest', 'want-sha', 'workflow', 'observing');
    INSERT INTO verified_delivery_evidence VALUES ('partial', 'intent', 'build', NULL, NULL, '{"status":"unknown"}', NULL, 2);
    INSERT INTO verified_delivery_evidence VALUES ('delivery', 'intent', 'build', 'digest', 'generation-1', '{"status":"verified"}', NULL, 2);
    INSERT INTO staging_evidence VALUES ('stage', 'run', 'intent', 'v1', 'learner', 'v1', 'smoke', 'observations', 'delivery', 'generation-1', 'ready', 8);
    INSERT INTO staging_samples VALUES ('stage', 'http', 'event', 3, 'digest', 'generation-1', 'healthy');
    INSERT INTO approval_events VALUES ('approve', 'promotion', 'app', 'run', 'owner', 'approved', 'stage', 'candidate-sha', 'digest', 'v1', 'v2', 9, NULL);
  `);
  assert.throws(() => db.exec("INSERT INTO verified_delivery_evidence VALUES ('bad-delivery', 'intent', 'build', NULL, NULL, '{\"status\":\"verified\"}', NULL, 3)"), /CHECK constraint/);
  assert.throws(() => db.exec("INSERT INTO staging_samples VALUES ('stage', 'http', 'takeover', 4, 'digest-2', 'generation-2', 'healthy')"), /sample does not match verified evidence/);
  assert.throws(() => db.exec("UPDATE approval_events SET decision = 'rejected' WHERE event_id = 'approve'"), /append-only/);
  assert.throws(() => db.exec("INSERT INTO production_dispatches (promotion_id,operation_key,decision_event_id,desired_commit,target_revision,requested_digest) VALUES ('promotion','prod-op','approve','prod-want','v2','wrong')"), /FOREIGN KEY constraint/);
  db.exec(`
    INSERT INTO production_dispatches (promotion_id,operation_key,decision_event_id,desired_commit,target_revision,requested_digest) VALUES ('promotion','prod-op','approve','prod-want','v2','digest');
    INSERT INTO production_claims VALUES ('promotion', 'prod-op', 'ci', 'prod-want', 'v2', 'digest', 10);
  `);
  assert.throws(() => db.exec("INSERT INTO production_claims VALUES ('promotion','prod-op','different-ci','prod-want','v2','digest',11)"), /UNIQUE constraint/);
  assert.deepEqual(db.prepare("PRAGMA foreign_key_check").all(), []);
  migrate(db, "down");
  assert.deepEqual(schema(db), []);
});

test("portfolio migrations preserve workspace scope, binding uniqueness and signal idempotency", (t) => {
  const db = new DatabaseSync(":memory:");
  t.after(() => db.close());
  migrate(db, "up");
  db.exec(`
    INSERT INTO repository_registrations VALUES ('ws', 'repo', 'project', 'refs/heads/main', 'sha', '{}');
    INSERT INTO repository_registrations VALUES ('other-ws', 'repo', 'project', 'refs/heads/main', 'sha', '{}');
    INSERT INTO provision_plans VALUES ('ws', 'first', 'starter', 'v1', '{}', 'digest-a', 0, 'queued', '2026-12-12T12:00:00Z');
    INSERT INTO provision_plans VALUES ('ws', 'other-preview', 'starter', 'v1', '{}', 'digest-b', 0, 'preview', '2026-12-12T12:00:00Z');
    INSERT INTO operational_incidents VALUES ('ws', 'i', 'project', 'staging', 'rule', 'fingerprint', 'version', 'a', 'b', 1, 'unverified', '[]', NULL);
    INSERT INTO operational_signal_receipts VALUES ('ws', 'source', 'evt', 'digest', 'i', 'c');
  `);
  assert.throws(() => db.exec("INSERT INTO repository_registrations VALUES ('ws', 'repo', 'second', 'refs/heads/main', 'sha', '{}')"), /UNIQUE constraint/);
  assert.throws(() => db.exec("INSERT INTO repository_registrations VALUES ('ws', 'other-repo', 'second', 'refs/tags/main', 'sha', '{}')"), /CHECK constraint/);
  assert.throws(() => db.exec("UPDATE provision_plans SET state = 'queued' WHERE plan_id = 'other-preview'"), /UNIQUE constraint/);
  assert.throws(() => db.exec("INSERT INTO operational_signal_receipts VALUES ('foreign', 'source', 'evt', 'digest', 'i', 'c')"), /FOREIGN KEY constraint/);
  assert.throws(() => db.exec("INSERT INTO operational_signal_receipts VALUES ('ws', 'source', 'evt', 'other-digest', 'i', 'd')"), /UNIQUE constraint/);
  assert.deepEqual(db.prepare("PRAGMA foreign_key_check").all(), []);
  migrate(db, "down");
  assert.deepEqual(schema(db), []);
});
