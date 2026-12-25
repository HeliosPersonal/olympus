// Fails an agent pull request that changes pipeline, deployment or guardrail files.
//
// usage: check-protected-paths.mjs --head-ref <ref> --author <login> --files <file>
//        [--protected <json>]... [--app-login <login>]
// Exit codes: 0 pass, 1 violation (one path per line), 2 usage.
// The matching copies crates/olympus-domain/src/tools/protected.rs.
import { readFileSync, realpathSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { fileURLToPath, pathToFileURL } from 'node:url';

const AGENT_PREFIX = 'olympus/';
const DEFAULT_LISTS = ['protected-paths.json', 'guardrail-paths.json'].map((name) =>
  fileURLToPath(new URL(`../release/${name}`, import.meta.url)),
);

const lower = (text) => text.replace(/[A-Z]/g, (c) => c.toLowerCase());

// `*` stands for any characters of one segment.
function wildcard(pattern, text) {
  const source = pattern
    .split('*')
    .map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
    .join('[^]*');
  return new RegExp(`^${source}$`).test(text);
}

// A leading `/` anchors at the root and a `**` segment stands for any number of segments.
function matches(pattern, file) {
  const parts = lower(file).split('/');
  // reached[n]: the pattern so far matches the first n segments of the path.
  let reached = parts.map(() => false);
  reached.unshift(true);
  for (const segment of pattern.replace(/^\/+/, '').split('/')) {
    if (segment === '**') {
      const first = reached.indexOf(true);
      if (first >= 0) reached.fill(true, first);
    } else {
      const want = lower(segment);
      reached = reached.map((_, n) => n > 0 && reached[n - 1] && wildcard(want, parts[n - 1]));
    }
  }
  return reached[parts.length];
}

export function check({ headRef, author, appLogin, files, patterns }) {
  const agent = headRef.startsWith(AGENT_PREFIX) || (Boolean(appLogin) && author === appLogin);
  const violations = agent
    ? files.filter((file) => patterns.some((pattern) => matches(pattern, file)))
    : [];
  return { agent, violations };
}

function main() {
  let values;
  let files;
  let patterns;
  try {
    ({ values } = parseArgs({
      options: {
        'head-ref': { type: 'string' },
        author: { type: 'string' },
        files: { type: 'string' },
        protected: { type: 'string', multiple: true },
        'app-login': { type: 'string', default: process.env.OLYMPUS_APP_LOGIN ?? '' },
      },
    }));
    if (!values['head-ref'] || !values.author || !values.files) {
      throw new Error('--head-ref, --author and --files are required');
    }
    files = readFileSync(values.files, 'utf8')
      .split('\n')
      // Git quotes a path that holds control characters.
      .map((line) => line.replace(/^"(.*)"$/, '$1'))
      .filter(Boolean);
    patterns = (values.protected ?? DEFAULT_LISTS).flatMap((list) =>
      JSON.parse(readFileSync(list, 'utf8')),
    );
  } catch (error) {
    console.error(`check-protected-paths: ${error.message}`);
    process.exitCode = 2;
    return;
  }
  const { violations } = check({
    headRef: values['head-ref'],
    author: values.author,
    appLogin: values['app-login'],
    files,
    patterns,
  });
  for (const file of violations) console.log(file);
  if (violations.length > 0) process.exitCode = 1;
}

// Node resolves links in import.meta.url, and a skipped main() would pass every pull request.
if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) main();
