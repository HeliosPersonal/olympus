// Acceptance tests for the Olympus image build and publish workflow (AC-13, T13).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { execFileSync, spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const read = (rel) => readFileSync(path.join(root, rel), 'utf8');
const WORKFLOW = '.github/workflows/images.yml';

const EXPECTED = [
  { name: 'olympus-api', dockerfile: 'deploy/docker/api.Dockerfile', bin: 'olympus-api' },
  { name: 'olympus-orchestrator', dockerfile: 'deploy/docker/orchestrator.Dockerfile', bin: 'olympus-orchestrator' },
  { name: 'olympus-telegram', dockerfile: 'deploy/docker/telegram.Dockerfile', bin: 'olympus-telegram' },
  { name: 'olympus-agent', dockerfile: 'images/agent/Dockerfile', bin: 'olympus-runner' },
  { name: 'olympus-agent-dotnet', dockerfile: 'images/agent/dotnet.Dockerfile', bin: 'olympus-runner' },
  { name: 'olympus-backup', dockerfile: 'deploy/docker/backup.Dockerfile', bin: 'backup.sh' },
];

// The text of one job under `jobs:`, from its key line to the next job key.
function jobBlock(yml, job) {
  const lines = yml.split('\n');
  const start = lines.findIndex((l) => l === `  ${job}:`);
  assert.ok(start >= 0, `job ${job} must exist`);
  let end = lines.length;
  for (let i = start + 1; i < lines.length; i++) {
    if (/^  [A-Za-z0-9_-]+:\s*$/.test(lines[i])) { end = i; break; }
  }
  return lines.slice(start, end).join('\n');
}

function workflow() {
  assert.ok(existsSync(path.join(root, WORKFLOW)), `${WORKFLOW} must exist`);
  return read(WORKFLOW);
}

test('images_manifest_lists_six_images', () => {
  const rel = 'deploy/release/images.json';
  assert.ok(existsSync(path.join(root, rel)), `${rel} must exist`);
  const images = JSON.parse(read(rel));
  assert.deepEqual(images.map((i) => i.name), EXPECTED.map((i) => i.name), 'exact image names in order');
  assert.deepEqual(images, EXPECTED, 'each entry has name, dockerfile and bin');
});

test('backup_image_runs_unprivileged', () => {
  const rel = 'deploy/docker/backup.Dockerfile';
  assert.ok(existsSync(path.join(root, rel)), `${rel} must exist`);
  const instructions = read(rel)
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line !== '' && !line.startsWith('#'));
  const users = instructions.filter((line) => /^USER\s/.test(line));
  assert.ok(users.length > 0, 'the image declares a USER');
  assert.equal(users.at(-1), 'USER 65532:65532', 'the last USER is the unprivileged 65532:65532');
  const from = instructions.find((line) => /^FROM\s/.test(line)) ?? '';
  assert.equal(
    from,
    'FROM postgres:18.6-alpine@sha256:9ba53c7d41ea093baf5c1ba635ba5434c4f979880527d49bb7d9237d3193085b',
    'the base image is pinned by digest',
  );
});

test('pull_request_builds_without_push', () => {
  const yml = workflow();
  const trigger = yml.slice(0, yml.indexOf('\njobs:'));
  for (const glob of [
    'crates/**', 'migrations/**', 'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', '.dockerignore',
    'images/agent/**', 'deploy/docker/**', 'deploy/release/**', '.github/workflows/images.yml',
  ]) {
    assert.ok(trigger.includes(glob), `pull_request paths must include ${glob}`);
  }
  const build = jobBlock(yml, 'build');
  assert.match(build, /if:\s*(\$\{\{\s*)?github\.event_name == 'pull_request'/, 'build runs only on pull_request');
  assert.match(build, /docker\/build-push-action@/);
  assert.match(build, /push:\s*false/, 'the build does not push');
  assert.doesNotMatch(build, /push:\s*true/);
  assert.doesNotMatch(build, /docker\/login-action/, 'the build does not log in to a registry');
  assert.doesNotMatch(build, /packages:\s*write/);
});

test('dry_run_image_builds', { timeout: 60 * 60 * 1000 }, () => {
  const revision = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8' }).trim();
  for (const image of EXPECTED) {
    assert.ok(existsSync(path.join(root, image.dockerfile)), `${image.dockerfile} must exist`);
    const result = spawnSync(
      'docker',
      [
        'build',
        '-f', image.dockerfile,
        '--label', `org.opencontainers.image.revision=${revision}`,
        '-t', `${image.name}:dryrun`,
        '.',
      ],
      {
        cwd: root,
        encoding: 'utf8',
        timeout: 40 * 60 * 1000,
        maxBuffer: 256 * 1024 * 1024,
        env: { ...process.env, DOCKER_BUILDKIT: '1' },
      },
    );
    assert.equal(result.error, undefined, `docker did not run: ${result.error}`);
    assert.equal(result.status, 0, `docker build for ${image.name} exited ${result.status}:\n${result.stderr.slice(-4000)}`);
  }
});

test('publish_only_from_main', () => {
  const yml = workflow();
  const publish = jobBlock(yml, 'publish');
  const cond = publish.split('\n').find((l) => /^\s+if:/.test(l)) ?? '';
  assert.match(cond, /github\.ref == 'refs\/heads\/main'/, `publish runs only on main: ${cond}`);
  assert.doesNotMatch(cond, /pull_request/, 'publish never runs for a pull request');
  assert.match(publish, /packages:\s*write/);
  assert.match(publish, /docker\/build-push-action@/);
  assert.match(publish, /push:\s*true/);
  assert.match(publish, /ghcr\.io\//, 'publish tags into GHCR');
});

test('provenance_disabled', () => {
  const publish = jobBlock(workflow(), 'publish');
  assert.match(publish, /provenance:\s*false/, 'one package version per push, no provenance');
  assert.match(publish, /sbom:\s*false/, 'one package version per push, no SBOM');
});

test('images_concurrency_keeps_every_push', () => {
  const yml = workflow();
  const match = yml.match(/^concurrency:\s*\n\s+group:\s*"([^"]+)"/m);
  assert.ok(match, 'images.yml declares a concurrency group');
  const group = match[1];
  assert.ok(group.includes('github.workflow') && group.includes('github.ref'), `the group keeps workflow and ref: ${group}`);
  // Each push to main gets its own group, so a later merge cannot cancel the publication of an earlier one.
  assert.ok(group.includes('github.sha'), `the group includes github.sha for push events: ${group}`);
  assert.match(group, /github\.event_name == 'push'/, `the sha is added only for push events: ${group}`);
  assert.match(yml, /cancel-in-progress:\s*"\$\{\{ github\.event_name == 'pull_request' \}\}"/);
});
