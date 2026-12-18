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

docker run -d --name "$name" -e POSTGRES_PASSWORD="$password" -p 127.0.0.1::5432 postgres:18.6 >/dev/null
for ((i=0; i<60; i++)); do
  if docker exec "$name" pg_isready -U postgres -d postgres >/dev/null 2>&1; then break; fi
  if [[ $i -eq 59 ]]; then echo "PostgreSQL fixture did not become ready" >&2; exit 1; fi
  sleep 1
done
port=$(docker port "$name" 5432/tcp | head -n 1)
port=${port##*:}
docker exec -e PGPASSWORD="$password" "$name" psql -v ON_ERROR_STOP=1 -U postgres -d postgres -c "CREATE TABLE public.olympus_fixture_marker (marker text NOT NULL); INSERT INTO public.olympus_fixture_marker VALUES ('$marker');" >/dev/null
export OLYMPUS_TEST_FIXTURE_MARKER="$marker"
export OLYMPUS_TEST_DATABASE_URL="postgres://postgres:${password}@127.0.0.1:${port}/postgres"
"$@"
