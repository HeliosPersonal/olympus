// Acceptance tests for the agent guard on pipeline and deployment files (AC-13, T13).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const read = (rel) => readFileSync(path.join(root, rel), 'utf8');
const GUARD = path.join(root, 'deploy/scripts/check-protected-paths.mjs');
const FIXTURE = path.join(root, 'deploy/tests/fixtures/protected-paths-cases.json');
const AGENT_HEAD = 'olympus/T1-x';
const HUMAN_AUTHOR = 'example-user';

const workDir = mkdtempSync(path.join(tmpdir(), 't13-guard-'));

function filesFile(name, paths) {
  const file = path.join(workDir, name);
  writeFileSync(file, `${paths.join('\n')}\n`);
  return file;
}

// Runs the guard with the default protected lists and an empty app login unless `env` says otherwise.
function runGuard(args, env = {}) {
  assert.ok(existsSync(GUARD), 'deploy/scripts/check-protected-paths.mjs must exist');
  const result = spawnSync(process.execPath, [GUARD, ...args], {
    cwd: root,
    encoding: 'utf8',
    timeout: 60_000,
    env: { ...process.env, OLYMPUS_APP_LOGIN: '', ...env },
  });
  assert.equal(result.error, undefined, `guard did not finish: ${result.error}`);
  return result;
}

function violationLines(result) {
  return result.stdout.split('\n').map((l) => l.trim()).filter(Boolean);
}

test('guard_matches_fixture', async (t) => {
  const rows = JSON.parse(readFileSync(FIXTURE, 'utf8'));
  assert.equal(rows.length, 36, 'the shared fixture has 36 rows');
  for (const row of rows) {
    await t.test(`${row.path} guard=${row.guard}`, () => {
      const files = filesFile('fixture-row.txt', [row.path]);
      const result = runGuard(['--head-ref', AGENT_HEAD, '--author', HUMAN_AUTHOR, '--files', files]);
      if (row.guard) {
        assert.equal(result.status, 1, `expected a violation for ${row.path}: ${result.stderr}`);
        assert.deepEqual(violationLines(result), [row.path], 'one violating path per line');
      } else {
        assert.equal(result.status, 0, `expected no violation for ${row.path}: ${result.stdout}${result.stderr}`);
      }
    });
  }
});

test('guard_usage_exits_2', () => {
  const result = runGuard([]);
  assert.equal(result.status, 2, `no arguments is a usage error: ${result.stderr}`);
  const missingFiles = runGuard(['--head-ref', AGENT_HEAD, '--author', HUMAN_AUTHOR]);
  assert.equal(missingFiles.status, 2, `missing --files is a usage error: ${missingFiles.stderr}`);
});

test('guard_ignores_human_branches', () => {
  const files = filesFile('human.txt', ['.github/workflows/rust.yml', 'deploy/docker/api.Dockerfile']);
  const result = runGuard(['--head-ref', 'feature/T1-x', '--author', HUMAN_AUTHOR, '--files', files]);
  assert.equal(result.status, 0, `a human branch is not an agent pull request: ${result.stdout}${result.stderr}`);
  assert.deepEqual(violationLines(result), []);
});

test('guard_covers_app_login', () => {
  const files = filesFile('app-login.txt', ['.github/workflows/rust.yml']);
  const result = runGuard(
    ['--head-ref', 'feature/T1-x', '--author', 'olympus-app', '--files', files],
    { OLYMPUS_APP_LOGIN: 'olympus-app' },
  );
  assert.equal(result.status, 1, `the app login makes the pull request an agent's: ${result.stderr}`);
  assert.deepEqual(violationLines(result), ['.github/workflows/rust.yml']);
});

test('guard_covers_guardrails', () => {
  const guarded = ['tools/arch/rules.toml', 'clippy.toml', 'crates/olympus-xtask/src/ci.rs'];
  for (const file of guarded) {
    const files = filesFile('guardrail.txt', [file]);
    const result = runGuard(['--head-ref', AGENT_HEAD, '--author', HUMAN_AUTHOR, '--files', files]);
    assert.equal(result.status, 1, `guardrail ${file} must be blocked for agents: ${result.stderr}`);
    assert.deepEqual(violationLines(result), [file]);
  }
});

test('codeowners_cover_protected_paths', () => {
  const patterns = JSON.parse(read('deploy/release/protected-paths.json'));
  const lines = read('.github/CODEOWNERS')
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith('#'));
  assert.ok(
    lines.some((l) => l.startsWith('.github/') && l.includes('@ViacheslavMelnichenko')),
    'the existing .github/ line keeps its owner',
  );
  for (const pattern of patterns) {
    // A leading `**/` or `/` and a trailing `**` are removed before matching the owner line.
    const stem = pattern
      .replace(/^\*\*\//, '')
      .replace(/^\//, '')
      .replace(/\*\*$/, '');
    const owner = lines.find((l) => {
      const token = l.split(/\s+/)[0];
      return token === stem || token === `/${stem}`;
    });
    assert.ok(owner, `CODEOWNERS has no line for protected pattern ${pattern} (stem ${stem})`);
    assert.ok(owner.includes('@ViacheslavMelnichenko'), `${owner} must name the owner`);
  }
});

test('protected_workflow_runs_script', () => {
  const rel = '.github/workflows/protected-paths.yml';
  assert.ok(existsSync(path.join(root, rel)), `${rel} must exist`);
  const yml = read(rel);
  assert.match(yml, /^on:\s*\n(?:.*\n)*?\s+pull_request:/m, 'runs on pull_request');
  assert.match(yml, /permissions:\s*\n\s+contents:\s*read/, 'contents read only');
  assert.match(yml, /concurrency:\s*\n\s+group:\s*"\$\{\{ github\.workflow \}\}-\$\{\{ github\.ref \}\}"/);
  assert.match(yml, /cancel-in-progress:\s*"\$\{\{ github\.event_name == 'pull_request' \}\}"/);

  const lines = yml.split('\n');
  const start = lines.findIndex((l) => l === '  guard:');
  assert.ok(start >= 0, 'one job named guard');
  let end = lines.length;
  for (let i = start + 1; i < lines.length; i++) {
    if (/^  [A-Za-z0-9_-]+:\s*$/.test(lines[i])) { end = i; break; }
  }
  const job = lines.slice(start, end).join('\n');
  assert.match(job, /name:\s*Check protected paths/);
  assert.match(job, /timeout-minutes:\s*10/);
  assert.ok(
    job.includes('git diff --name-only --no-renames origin/$GITHUB_BASE_REF...HEAD'),
    'changed files come from the base...head diff',
  );
  assert.ok(job.includes('check-protected-paths.mjs'), 'the job runs the guard script');
  assert.match(job, /OLYMPUS_APP_LOGIN:\s*\$\{\{ vars\.OLYMPUS_APP_LOGIN \}\}/);
  assert.match(job, /env:[\s\S]*HEAD_REF:\s*\$\{\{ github\.head_ref \}\}/, 'head ref reaches the shell through env');
  const script = job.slice(job.indexOf('run:'));
  assert.doesNotMatch(
    script,
    /\$\{\{\s*(github\.head_ref|github\.event\.pull_request\.head\.ref|github\.event\.pull_request\.user\.login)/,
    'untrusted values are never interpolated into the run script',
  );
});

// The `run:` script of the guard step, read from the workflow and dedented.
function guardStepScript() {
  const lines = read('.github/workflows/protected-paths.yml').split('\n');
  const step = lines.findIndex((l) => l.trim() === '- name: Check the changed files of agent pull requests');
  assert.ok(step >= 0, 'the guard step must exist');
  const runAt = lines.findIndex((l, i) => i > step && /^\s+run: \|\s*$/.test(l));
  assert.ok(runAt > step, 'the guard step has a run block');
  const runIndent = lines[runAt].match(/^\s*/)[0].length;
  const body = [];
  for (let i = runAt + 1; i < lines.length; i++) {
    const line = lines[i];
    if (line.trim() !== '' && line.match(/^\s*/)[0].length <= runIndent) break;
    body.push(line);
  }
  const indents = body.filter((l) => l.trim() !== '').map((l) => l.match(/^\s*/)[0].length);
  const cut = Math.min(...indents);
  return body.map((l) => l.slice(Math.min(cut, l.length))).join('\n');
}

function git(cwd, ...args) {
  const result = spawnSync('git', args, {
    cwd,
    encoding: 'utf8',
    timeout: 60_000,
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: 'test', GIT_AUTHOR_EMAIL: 'test@example.invalid',
      GIT_COMMITTER_NAME: 'test', GIT_COMMITTER_EMAIL: 'test@example.invalid',
    },
  });
  assert.equal(result.status, 0, `git ${args.join(' ')}: ${result.stderr}`);
  return result.stdout.trim();
}

// A base commit and an agent branch that changes a protected file. `prScript` replaces the PR's
// copy of the guard script; `baseHasGuard` decides whether the base commit carries the script.
function guardRepo({ baseHasGuard, prScript }) {
  const dir = mkdtempSync(path.join(tmpdir(), 't13-workflow-'));
  git(dir, 'init', '-q', '-b', 'main');
  const put = (rel, text) => {
    mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
    writeFileSync(path.join(dir, rel), text);
  };
  put('.github/workflows/rust.yml', 'name: Rust\n');
  if (baseHasGuard) {
    put('deploy/scripts/check-protected-paths.mjs', readFileSync(GUARD, 'utf8'));
    put('deploy/release/protected-paths.json', read('deploy/release/protected-paths.json'));
    put('deploy/release/guardrail-paths.json', read('deploy/release/guardrail-paths.json'));
  }
  git(dir, 'add', '-A');
  git(dir, 'commit', '-q', '-m', 'base');
  git(dir, 'update-ref', 'refs/remotes/origin/main', 'HEAD');
  git(dir, 'checkout', '-q', '-b', 'olympus/T1-x');
  put('.github/workflows/rust.yml', 'name: Rust\n# agent edit\n');
  if (prScript !== undefined) put('deploy/scripts/check-protected-paths.mjs', prScript);
  if (!baseHasGuard) {
    put('deploy/scripts/check-protected-paths.mjs', readFileSync(GUARD, 'utf8'));
    put('deploy/release/protected-paths.json', read('deploy/release/protected-paths.json'));
    put('deploy/release/guardrail-paths.json', read('deploy/release/guardrail-paths.json'));
  }
  git(dir, 'add', '-A');
  git(dir, 'commit', '-q', '-m', 'agent change');
  return dir;
}

function runGuardStep(dir) {
  const result = spawnSync('bash', ['-c', guardStepScript()], {
    cwd: dir,
    encoding: 'utf8',
    timeout: 120_000,
    env: {
      ...process.env,
      GITHUB_BASE_REF: 'main',
      HEAD_REF: 'olympus/T1-x',
      PR_AUTHOR: HUMAN_AUTHOR,
      OLYMPUS_APP_LOGIN: '',
      RUNNER_TEMP: dir,
    },
  });
  assert.equal(result.error, undefined, `the guard step did not finish: ${result.error}`);
  return result;
}

test('workflow_guard_uses_base_script', () => {
  // The pull request replaces the guard with a no-op. The base copy must still flag the change.
  const dir = guardRepo({ baseHasGuard: true, prScript: '// tampered: never checks anything\n' });
  const result = runGuardStep(dir);
  assert.equal(result.status, 1, `the base guard flags .github/workflows/rust.yml: ${result.stdout}${result.stderr}`);
  assert.ok(violationLines(result).includes('.github/workflows/rust.yml'), result.stdout);
});

test('workflow_guard_falls_back_to_pr_copy_without_base_script', () => {
  // Bootstrap: the base commit has no guard, so the pull request's copy runs.
  const dir = guardRepo({ baseHasGuard: false });
  const result = runGuardStep(dir);
  assert.equal(result.status, 1, `the pull request copy flags the change: ${result.stdout}${result.stderr}`);
  assert.ok(violationLines(result).includes('.github/workflows/rust.yml'), result.stdout);
});
