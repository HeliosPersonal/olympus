// Assembles and validates release-manifest.json: the source revision and every image by digest.
//
// usage: release-manifest.mjs --revision <40 hex> --digests <dir> --out <file>
// <dir> holds one {"name","digest"} JSON file per published image.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { fileURLToPath, pathToFileURL } from 'node:url';

const REGISTRY = 'ghcr.io/heliospersonal';
const REFERENCE = /^ghcr\.io\/heliospersonal\/[a-z0-9-]+@sha256:[0-9a-f]{64}$/;
const IMAGES = fileURLToPath(new URL('../release/images.json', import.meta.url));

const expectedNames = () => JSON.parse(readFileSync(IMAGES, 'utf8')).map((image) => image.name);

export function validate(manifest) {
  const fail = (message) => {
    throw new Error(`invalid release manifest: ${message}`);
  };
  if (manifest?.schema_version !== 1) fail('schema_version must be 1');
  if (!/^[0-9a-f]{40}$/.test(manifest.source_revision)) fail('source_revision must be 40 hex');
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$/.test(manifest.built_at)) {
    fail('built_at must be a UTC ISO time');
  }
  if (!Array.isArray(manifest.images)) fail('images must be an array');
  const names = manifest.images.map((image) => image.name);
  const expected = expectedNames();
  if (JSON.stringify([...names].sort()) !== JSON.stringify([...expected].sort())) {
    fail(`images must be exactly ${expected.join(', ')}, got ${names.join(', ')}`);
  }
  for (const { name, reference } of manifest.images) {
    if (!REFERENCE.test(reference) || !reference.startsWith(`${REGISTRY}/${name}@`)) {
      fail(`bad reference for ${name}: ${reference}`);
    }
  }
  return manifest;
}

export function assemble({ sourceRevision, builtAt, images }) {
  const order = expectedNames();
  return validate({
    schema_version: 1,
    source_revision: sourceRevision,
    built_at: builtAt,
    images: [...images]
      .sort((a, b) => order.indexOf(a.name) - order.indexOf(b.name))
      .map(({ name, digest }) => ({ name, reference: `${REGISTRY}/${name}@${digest}` })),
  });
}

function main() {
  const { values } = parseArgs({
    options: { revision: { type: 'string' }, digests: { type: 'string' }, out: { type: 'string' } },
  });
  if (!values.revision || !values.digests || !values.out) {
    console.error('usage: release-manifest.mjs --revision <sha> --digests <dir> --out <file>');
    process.exit(2);
  }
  const images = readdirSync(values.digests, { recursive: true })
    .filter((file) => file.endsWith('.json'))
    .map((file) => JSON.parse(readFileSync(path.join(values.digests, file), 'utf8')));
  const manifest = assemble({
    sourceRevision: values.revision,
    builtAt: new Date().toISOString(),
    images,
  });
  writeFileSync(values.out, `${JSON.stringify(manifest, null, 2)}\n`);
  console.log(JSON.stringify(manifest));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
