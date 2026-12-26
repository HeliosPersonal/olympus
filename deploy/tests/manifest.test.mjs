// Acceptance tests for the release manifest that records digests and the source revision (AC-13, T13).
// The contract names `assemble` and `validate` exported by deploy/scripts/release-manifest.mjs.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const SCRIPT = path.join(root, 'deploy/scripts/release-manifest.mjs');
const SOURCE = '0123456789abcdef0123456789abcdef01234567';
const BUILT_AT = '2026-12-25T10:00:00Z';
const REFERENCE = /^ghcr\.io\/heliospersonal\/[a-z0-9-]+@sha256:[0-9a-f]{64}$/;

const digestOf = (n) => `sha256:${n.toString(16).padStart(64, '0')}`;
function names() {
  const rel = 'deploy/release/images.json';
  assert.ok(existsSync(path.join(root, rel)), `${rel} must exist`);
  return JSON.parse(readFileSync(path.join(root, rel), 'utf8')).map((i) => i.name);
}
const inputs = () => names().map((name, i) => ({ name, digest: digestOf(i + 1) }));

async function load() {
  assert.ok(existsSync(SCRIPT), 'deploy/scripts/release-manifest.mjs must exist');
  const mod = await import(pathToFileURL(SCRIPT).href);
  assert.equal(typeof mod.assemble, 'function', 'release-manifest.mjs must export assemble()');
  assert.equal(typeof mod.validate, 'function', 'release-manifest.mjs must export validate()');
  return mod;
}

test('manifest_records_source_revision', async () => {
  const { assemble, validate } = await load();
  const manifest = assemble({ sourceRevision: SOURCE, builtAt: BUILT_AT, images: inputs() });
  assert.equal(manifest.schema_version, 1);
  assert.equal(manifest.source_revision, SOURCE, 'the source revision is recorded');
  assert.match(manifest.source_revision, /^[0-9a-f]{40}$/);
  assert.match(manifest.built_at, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$/, 'built_at is UTC ISO');
  assert.deepEqual(manifest.images.map((i) => i.name), names(), 'one entry per images.json name');
  for (const [i, entry] of manifest.images.entries()) {
    assert.equal(entry.reference, `ghcr.io/heliospersonal/${entry.name}@${digestOf(i + 1)}`);
  }
  assert.doesNotThrow(() => validate(manifest), 'a freshly assembled manifest validates');
});

test('manifest_rejects_bad_reference', async () => {
  const { assemble, validate } = await load();
  const good = assemble({ sourceRevision: SOURCE, builtAt: BUILT_AT, images: inputs() });
  const bad = {
    tag: 'ghcr.io/heliospersonal/olympus-api:latest',
    short: 'ghcr.io/heliospersonal/olympus-api@sha256:abc123',
    uppercase: `ghcr.io/heliospersonal/olympus-api@sha256:${'A'.repeat(64)}`,
    otherRegistry: `docker.io/heliospersonal/olympus-api@${digestOf(1)}`,
  };
  for (const [label, reference] of Object.entries(bad)) {
    const tampered = structuredClone(good);
    tampered.images[0].reference = reference;
    assert.throws(() => validate(tampered), Error, `validate must reject the ${label} reference`);
  }
});

test('every_reference_is_pinned_by_digest', async () => {
  const { assemble } = await load();
  const manifest = assemble({ sourceRevision: SOURCE, builtAt: BUILT_AT, images: inputs() });
  assert.equal(manifest.images.length, names().length);
  for (const entry of manifest.images) {
    assert.ok(entry.reference.includes('@sha256:'), `${entry.name} is deployed by digest`);
    assert.match(entry.reference, REFERENCE, `${entry.name} reference shape`);
  }
});
