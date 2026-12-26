#!/usr/bin/env bash
# Records the statements that the workspace tests run as olympus_app into the query corpus of the
# previous release. Run: tools/sdd/postgres-fixture.sh deploy/scripts/capture-queries.sh
# Arguments go to the test binaries.
# The environment of a full workspace test run must be set (see docs/ci.md).
set -euo pipefail

: "${OLYMPUS_TEST_DATABASE_URL:?run under tools/sdd/postgres-fixture.sh}"
root=$(cd "$(dirname "$0")/../.." && pwd)
corpus="$root/crates/olympus-postgres/tests/fixtures/schema_compat/previous_release.sql"
port=${OLYMPUS_TEST_DATABASE_URL##*:}
port=${port%%/*}
container=""
for id in $(docker ps -q); do
  if [[ $(docker port "$id" 5432/tcp 2>/dev/null | head -n 1) == *":$port" ]]; then container=$id; fi
done
[[ -n "$container" ]] || { echo "no fixture container on port $port" >&2; exit 1; }

sql() { docker exec "$container" psql -v ON_ERROR_STOP=1 -U postgres -d postgres -c "$1" >/dev/null; }
sql "ALTER SYSTEM SET log_statement = 'all'"
sql "ALTER SYSTEM SET log_line_prefix = '%u '"
sql "SELECT pg_reload_conf()"

log=$(mktemp)
trap 'rm -f "$log"' EXIT
# The two tests that read the corpus are left out, so that a first capture can write it.
(cd "$root" && cargo test --workspace --locked -- \
  --skip previous_release_queries_prepare_after_migration --skip breaking_migration_is_detected "$@")
docker logs "$container" >"$log" 2>&1
node "$root/deploy/scripts/write-corpus.mjs" "$log" "$corpus"
