// Acceptance tests for GHCR retention with rollback candidates (AC-13, T13).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const read = (rel) => readFileSync(path.join(root, rel), 'utf8');
const SCRIPT = path.join(root, 'deploy/scripts/ghcr-retention.mjs');
const GHCR_FIXTURE = 'deploy/tests/fixtures/ghcr-versions.json';
const DEPLOYED_FIXTURE = 'deploy/tests/fixtures/deployed.json';
const STUB = path.join(root, 'deploy/tests/support/github-stub.mjs');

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

// Runs the CLI with the offline GitHub stub; `listing` and `candidates` are file paths.
function runCli(extra, { listing = GHCR_FIXTURE, candidates = DEPLOYED_FIXTURE, log } = {}) {
  assert.ok(existsSync(SCRIPT), 'deploy/scripts/ghcr-retention.mjs must exist');
  const env = { ...process.env, GH_TOKEN: '', STUB_VERSIONS: path.join(root, listing), STUB_LOG: log ?? '' };
  return spawnSync(
    process.execPath,
    [
      '--import', pathToFileURL(STUB).href,
      SCRIPT,
      '--owner', 'heliospersonal',
      '--image', 'olympus-api',
      '--candidates', candidates,
      ...extra,
    ],
    { cwd: root, encoding: 'utf8', timeout: 60_000, env },
  );
}

function deleteRequests(log) {
  if (!existsSync(log)) return [];
  return readFileSync(log, 'utf8').split('\n').filter((line) => line.startsWith('DELETE '));
}

function newLog() {
  return path.join(mkdtempSync(path.join(tmpdir(), 't13-retention-')), 'requests.log');
}

// A candidate file written next to the test run, so the fixture stays untouched.
function candidateFile(history) {
  const file = path.join(mkdtempSync(path.join(tmpdir(), 't13-candidates-')), 'deployed.json');
  writeFileSync(file, JSON.stringify({ history }));
  return file;
}

test('retention_cli_defaults_to_dry_run', async () => {
  const plan = await loadPlan();
  const expected = plan({ versions, candidates, keep: 10 });
  const log = newLog();
  const result = runCli([], { log });
  assert.equal(result.error, undefined, `script did not finish: ${result.error}`);
  assert.equal(result.status, 0, `exit ${result.status}: ${result.stderr}`);
  const events = result.stdout.split('\n').filter(Boolean).map((line) => JSON.parse(line));
  const dry = events.find((e) => e.event === 'dry_run');
  assert.ok(dry, `a dry_run event is printed: ${result.stdout}`);
  assert.deepEqual(dry.delete, expected.delete, 'the exact delete list');
  assert.deepEqual(dry.keep, expected.keep, 'the exact keep list');
  assert.equal(dry.delete_count, 13);
  assert.deepEqual(deleteRequests(log), [], 'a dry run sends no DELETE');
});

test('retention_apply_deletes_planned_versions', async () => {
  const plan = await loadPlan();
  const expected = plan({ versions, candidates, keep: 10 });
  const log = newLog();
  const result = runCli(['--apply'], { log });
  assert.equal(result.status, 0, `apply of a valid plan exits 0: ${result.stderr}`);
  const deleted = deleteRequests(log).map((line) => Number(line.split('/').pop()));
  const expectedIds = expected.delete.map((digest) => idOf(digest));
  assert.deepEqual([...deleted].sort((a, b) => a - b), [...expectedIds].sort((a, b) => a - b));
});

function idOf(digest) {
  return ghcr.versions.find((v) => v.name === digest).id;
}

test('retention_apply_refuses_without_verified_candidate', () => {
  // The candidate digest is not among the listed versions, so no rollback target exists.
  const missing = `sha256:${'0'.repeat(64)}`;
  const file = candidateFile([{ digest: missing, image: 'olympus-api', deployed_at: '2026-11-02T08:00:00Z', verified: true }]);
  const log = newLog();
  const result = runCli(['--apply'], { candidates: file, log });
  assert.notEqual(result.status, 0, `apply without a verified candidate must exit non-zero: ${result.stdout}`);
  assert.deepEqual(deleteRequests(log), [], 'nothing is deleted');
  assert.doesNotMatch(result.stdout, /"event":"deleted"/);

  // The dry run still reports the plan.
  const dry = runCli([], { candidates: file, log: newLog() });
  assert.ok(dry.stdout.includes('"event":"dry_run"'), `the dry run still reports: ${dry.stdout}${dry.stderr}`);
});

test('retention_apply_refuses_malformed_candidates', () => {
  // Each case also holds one valid, listed, verified candidate, so only the malformed entry can refuse.
  const [first, second] = ghcr.versions.map((v) => v.name);
  const valid = { digest: second, image: 'olympus-api', deployed_at: '2026-11-02T08:00:00Z', verified: true };
  const cases = {
    digest: [
      { digest: 'sha256:XYZ', image: 'olympus-api', deployed_at: '2026-11-02T08:00:00Z', verified: true },
      valid,
    ],
    verified: [
      { digest: first, image: 'olympus-api', deployed_at: '2026-11-02T08:00:00Z', verified: 'yes' },
      valid,
    ],
  };
  for (const [label, history] of Object.entries(cases)) {
    const log = newLog();
    const result = runCli(['--apply'], { candidates: candidateFile(history), log });
    assert.notEqual(result.status, 0, `a malformed ${label} must stop apply: ${result.stdout}`);
    assert.deepEqual(deleteRequests(log), [], `a malformed ${label} deletes nothing`);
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
