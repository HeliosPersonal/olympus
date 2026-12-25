// Acceptance tests for GHCR retention with rollback candidates (AC-13, T13).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const read = (rel) => readFileSync(path.join(root, rel), 'utf8');
const SCRIPT = path.join(root, 'deploy/scripts/ghcr-retention.mjs');
const GHCR_FIXTURE = 'deploy/tests/fixtures/ghcr-versions.json';
const DEPLOYED_FIXTURE = 'deploy/tests/fixtures/deployed.json';

const ghcr = JSON.parse(read(GHCR_FIXTURE));
const deployed = JSON.parse(read(DEPLOYED_FIXTURE));
const versions = ghcr.versions.map((v) => ({ id: v.id, digest: v.name, created_at: v.created_at }));
const candidates = deployed.history.filter((e) => e.verified).map((e) => e.digest);

async function loadPlan() {
  assert.ok(existsSync(SCRIPT), 'deploy/scripts/ghcr-retention.mjs must exist');
  const mod = await import(pathToFileURL(SCRIPT).href);
  assert.equal(typeof mod.plan, 'function', 'ghcr-retention.mjs must export plan()');
  return mod.plan;
}

// Digests of the newest `n` versions by created_at.
function newest(list, n) {
  return [...list]
    .sort((a, b) => Date.parse(b.created_at) - Date.parse(a.created_at))
    .slice(0, n)
    .map((v) => v.digest);
}

test('retention_keeps_ten_and_candidates', async () => {
  const plan = await loadPlan();
  assert.equal(versions.length, 25, 'fixture holds 25 versions');
  assert.equal(candidates.length, 2, 'fixture holds 2 rollback candidates');
  const result = plan({ versions, candidates, keep: 10 });
  assert.equal(result.keep.length, 12, `keep ${JSON.stringify(result.keep)}`);
  assert.equal(result.delete.length, 13, `delete ${JSON.stringify(result.delete)}`);
  for (const digest of newest(versions, 10)) {
    assert.ok(result.keep.includes(digest), `newest ten digest ${digest} must be kept`);
  }
  for (const digest of candidates) {
    assert.ok(result.keep.includes(digest), `rollback candidate ${digest} must be kept`);
    assert.ok(!result.delete.includes(digest), `rollback candidate ${digest} must not be deleted`);
  }
  const all = [...result.keep, ...result.delete].sort();
  assert.deepEqual(all, versions.map((v) => v.digest).sort(), 'every version is kept or deleted exactly once');
});

test('retention_keeps_all_when_fewer_than_ten', async () => {
  const plan = await loadPlan();
  const fewer = [...versions].sort((a, b) => a.id - b.id).slice(0, 5);
  const result = plan({ versions: fewer, candidates, keep: 10 });
  assert.deepEqual([...result.keep].sort(), fewer.map((v) => v.digest).sort());
  assert.deepEqual(result.delete, []);
});

test('retention_cli_defaults_to_dry_run', async () => {
  const plan = await loadPlan();
  const expectedDelete = plan({ versions, candidates, keep: 10 }).delete;
  assert.equal(expectedDelete.length, 13);
  const result = spawnSync(
    process.execPath,
    [
      SCRIPT,
      '--owner', 'heliospersonal',
      '--image', 'olympus-api',
      '--fixture', GHCR_FIXTURE,
      '--candidates', DEPLOYED_FIXTURE,
    ],
    { cwd: root, encoding: 'utf8', timeout: 60_000, env: { ...process.env, GH_TOKEN: '' } },
  );
  assert.equal(result.error, undefined, `script did not finish: ${result.error}`);
  assert.equal(result.status, 0, `exit ${result.status}: ${result.stderr}`);
  const out = result.stdout + result.stderr;
  for (const digest of expectedDelete) {
    assert.ok(out.includes(digest), `dry-run output must list the planned delete ${digest}`);
  }
});

test('retention_schedule_never_applies', () => {
  const yml = read('.github/workflows/ghcr-retention.yml');
  assert.ok(yml.includes('cron: "17 3 * * 1"'), 'weekly schedule at 03:17 on Mondays');
  assert.match(yml, /workflow_dispatch:/);
  const dispatch = yml.slice(yml.indexOf('workflow_dispatch:'), yml.indexOf('jobs:'));
  assert.match(dispatch, /apply:[\s\S]*type:\s*boolean/);
  assert.match(dispatch, /default:\s*false/);

  const jobs = yml.slice(yml.indexOf('jobs:'));
  const block = (name) => {
    const lines = jobs.split('\n');
    const start = lines.findIndex((l) => l === `  ${name}:`);
    assert.ok(start >= 0, `job ${name} must exist`);
    let end = lines.length;
    for (let i = start + 1; i < lines.length; i++) {
      if (/^  [A-Za-z0-9_-]+:\s*$/.test(lines[i])) { end = i; break; }
    }
    return lines.slice(start, end).join('\n');
  };

  const plan = block('plan');
  assert.match(plan, /packages:\s*read/, 'plan job is read-only');
  assert.match(plan, /timeout-minutes:\s*10/);
  assert.doesNotMatch(plan, /--apply/, 'the plan job never applies');

  const apply = block('apply');
  assert.match(apply, /packages:\s*write/);
  assert.match(apply, /timeout-minutes:\s*15/);
  const ifLine = apply.split('\n').find((l) => /^\s+if:/.test(l)) ?? '';
  assert.ok(ifLine.includes("github.event_name == 'workflow_dispatch'"), `apply must need a dispatch: ${ifLine}`);
  assert.ok(ifLine.includes("github.ref == 'refs/heads/main'"), `apply must need main: ${ifLine}`);
  assert.ok(ifLine.includes('inputs.apply'), `apply must need the apply input: ${ifLine}`);
  assert.ok(!ifLine.includes('schedule'), 'the schedule path must never reach apply');
});
