// Turns a PostgreSQL log with `log_line_prefix = '%u '` into the query corpus: the data statements
// that olympus_app executed, one per line, deduplicated and sorted.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const [, , logFile, corpusFile] = process.argv;
if (!logFile || !corpusFile) {
  console.error('usage: write-corpus.mjs <postgres log> <corpus>');
  process.exit(2);
}

const EXECUTE = /^olympus_app LOG:  execute [^:]*: (.*)$/;
const DATA = /^(SELECT|INSERT|UPDATE|DELETE|WITH)\b/i;

// Drops comments and collapses white space, leaving quoted text as it is.
function normalize(sql) {
  const parts = sql.match(/'(?:[^']|'')*'|"(?:[^"]|"")*"|--[^\n]*|\/\*[\s\S]*?\*\/|\s+|[^'"\s\-/]+|./g);
  return (parts ?? [])
    .map((part) => (/^(--|\/\*|\s)/.test(part) ? ' ' : part))
    .join('')
    .replace(/ {2,}(?=(?:[^']*'[^']*')*[^']*$)/g, ' ')
    .trim()
    .replace(/;$/, '');
}

const statements = new Set();
let current = null;
const flush = () => {
  if (current === null) return;
  const sql = normalize(current);
  if (DATA.test(sql)) statements.add(sql);
  current = null;
};
for (const line of readFileSync(logFile, 'utf8').split('\n')) {
  // PostgreSQL indents the continuation lines of a message with a tab.
  if (current !== null && line.startsWith('\t')) {
    current += `\n${line.slice(1)}`;
    continue;
  }
  flush();
  current = EXECUTE.exec(line)?.[1] ?? null;
}
flush();

// Parameter types added by hand stay with their statement.
const types = new Map();
if (existsSync(corpusFile)) {
  let pending = null;
  for (const line of readFileSync(corpusFile, 'utf8').split('\n')) {
    if (line.startsWith('-- types:')) pending = line;
    else if (line && !line.startsWith('--')) {
      if (pending) types.set(line, pending);
      pending = null;
    }
  }
}

const blocks = [...statements].sort().map((sql, i) => {
  const name = `-- name: q${String(i + 1).padStart(4, '0')}`;
  return [name, types.get(sql), sql].filter(Boolean).join('\n');
});
writeFileSync(corpusFile, `${blocks.join('\n\n')}\n`);
console.log(`wrote ${statements.size} statements to ${corpusFile}`);
