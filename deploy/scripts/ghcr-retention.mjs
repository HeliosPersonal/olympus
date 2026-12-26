// Plans, and with --apply performs, the deletion of old GHCR image versions. The newest versions and
// every rollback candidate are kept.
//
// usage: ghcr-retention.mjs --owner <o> --image <name> [--keep 10]
//        [--candidates deploy/release/deployed.json] [--fixture <file>] [--apply]
import { readFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { pathToFileURL } from 'node:url';

const API = 'https://api.github.com';
const PAGE_SIZE = 100;

export function plan({ versions, candidates, keep = 10 }) {
  const newest = [...versions].sort(
    (a, b) => Date.parse(b.created_at) - Date.parse(a.created_at) || b.id - a.id,
  );
  const kept = new Set([...newest.slice(0, keep).map((v) => v.digest), ...candidates]);
  const digests = newest.map((v) => v.digest);
  return {
    keep: digests.filter((digest) => kept.has(digest)),
    delete: digests.filter((digest) => !kept.has(digest)),
  };
}

const DIGEST = /^sha256:[0-9a-f]{64}$/;

// The verified digests, and whether every entry of the history is well formed.
function readCandidates(file) {
  const { history } = JSON.parse(readFileSync(file, 'utf8'));
  return {
    candidates: history.filter((e) => e?.verified === true).map((e) => e.digest),
    wellFormed: history.every((e) => DIGEST.test(e?.digest) && typeof e.verified === 'boolean'),
  };
}

// Deleting needs a trustworthy file that names at least one of the listed versions.
function refuseUnsafeApply({ candidates, wellFormed }, versions) {
  if (!wellFormed) throw new Error('nothing deleted: malformed entry in the candidates file');
  const listed = new Set(versions.map((v) => v.digest));
  if (versions.length > 0 && !candidates.some((digest) => listed.has(digest))) {
    throw new Error('nothing deleted: no verified rollback candidate among the listed versions');
  }
}

class UsageError extends Error {}

function options() {
  let values;
  try {
    ({ values } = parseArgs({
      options: {
        owner: { type: 'string' },
        image: { type: 'string' },
        keep: { type: 'string', default: '10' },
        candidates: { type: 'string', default: 'deploy/release/deployed.json' },
        fixture: { type: 'string' },
        apply: { type: 'boolean', default: false },
      },
    }));
  } catch (error) {
    throw new UsageError(error.message);
  }
  const keep = Number(values.keep);
  if (!values.owner || !values.image) throw new UsageError('--owner and --image are required');
  if (!Number.isInteger(keep) || keep < 1) throw new UsageError('--keep must be at least 1');
  if (values.apply && values.fixture) throw new UsageError('--apply cannot be used with --fixture');
  return { ...values, keep };
}

function github(url, method = 'GET') {
  const headers = {
    accept: 'application/vnd.github+json',
    'x-github-api-version': '2022-11-28',
    'user-agent': 'olympus-ghcr-retention',
  };
  if (process.env.GH_TOKEN) headers.authorization = `Bearer ${process.env.GH_TOKEN}`;
  return fetch(url, { method, headers });
}

// Every version of the package, or null when the package does not exist.
async function listVersions(base) {
  const all = [];
  for (let page = 1; ; page++) {
    const response = await github(`${base}?per_page=${PAGE_SIZE}&page=${page}`);
    if (response.status === 404) return null;
    if (!response.ok) throw new Error(`listing versions failed: HTTP ${response.status}`);
    const batch = await response.json();
    all.push(...batch);
    if (batch.length < PAGE_SIZE) return all;
  }
}

async function main() {
  const args = options();
  const base = `${API}/orgs/${encodeURIComponent(args.owner)}/packages/container/${encodeURIComponent(args.image)}/versions`;
  const listed = args.fixture
    ? JSON.parse(readFileSync(args.fixture, 'utf8')).versions
    : await listVersions(base);
  if (listed === null) {
    console.log(JSON.stringify({ image: args.image, event: 'no_package' }));
    return;
  }
  // An unreadable candidate file stops the run: nothing is deleted without it.
  const rollback = readCandidates(args.candidates);
  const versions = listed.map((v) => ({ id: v.id, digest: v.name, created_at: v.created_at }));
  const result = plan({ versions, candidates: rollback.candidates, keep: args.keep });
  console.log(
    JSON.stringify({
      image: args.image,
      event: args.apply ? 'apply' : 'dry_run',
      keep_count: result.keep.length,
      delete_count: result.delete.length,
      ...result,
    }),
  );
  if (!args.apply) return;
  refuseUnsafeApply(rollback, versions);
  const doomed = new Set(result.delete);
  for (const version of versions.filter((v) => doomed.has(v.digest))) {
    const response = await github(`${base}/${version.id}`, 'DELETE');
    if (!response.ok) throw new Error(`deleting ${version.digest} failed: HTTP ${response.status}`);
    console.log(JSON.stringify({ image: args.image, event: 'deleted', digest: version.digest }));
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error) => {
    console.error(`ghcr-retention: ${error.message}`);
    process.exitCode = error instanceof UsageError ? 2 : 1;
  });
}
