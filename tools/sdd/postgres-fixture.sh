#!/usr/bin/env bash
set -euo pipefail

if [[ $# -eq 0 ]]; then
  echo "Usage: $0 command [args...]" >&2
  exit 2
fi
marker=$(openssl rand -hex 32)
password=$(openssl rand -hex 32)
name="olympus-fixture-${marker:0:16}"
cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

image=postgres:18.6
# The registry sometimes drops a connection, so a missing image is pulled with retries.
if ! docker image inspect "$image" >/dev/null 2>&1; then
  for attempt in 1 2 3; do
    if docker pull --quiet "$image" >/dev/null; then break; fi
    if [[ $attempt -eq 3 ]]; then echo "Cannot pull $image" >&2; exit 1; fi
    sleep $((attempt * 5))
  done
fi
# The container is removed after the command, so durability would only cost time.
docker run -d --name "$name" -e POSTGRES_PASSWORD="$password" -p 127.0.0.1::5432 "$image" \
  -c fsync=off -c synchronous_commit=off -c full_page_writes=off >/dev/null
for ((i=0; i<60; i++)); do
  if docker exec "$name" pg_isready -h 127.0.0.1 -U postgres -d postgres >/dev/null 2>&1; then break; fi
  if [[ $i -eq 59 ]]; then echo "PostgreSQL fixture did not become ready" >&2; exit 1; fi
  sleep 1
done
port=$(docker port "$name" 5432/tcp | head -n 1)
port=${port##*:}
docker exec -e PGPASSWORD="$password" "$name" psql -v ON_ERROR_STOP=1 -U postgres -d postgres -c "COMMENT ON DATABASE postgres IS 'olympus-test-fixture:$marker';" >/dev/null
export OLYMPUS_TEST_FIXTURE_TOKEN="$marker"
export OLYMPUS_TEST_DATABASE_URL="postgres://postgres:${password}@127.0.0.1:${port}/postgres"
"$@"
