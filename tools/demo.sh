#!/usr/bin/env bash
# Local clickable prototype: portal, olympus-api, orchestrator with fake agents, analyst, CI,
# GitHub and OIDC, and a disposable PostgreSQL. Ctrl+C stops everything. See docs/demo.md.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# A shell without the rustup profile would otherwise make the launcher exit without a word.
command -v cargo >/dev/null || PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
command -v cargo >/dev/null || { echo "cargo is not installed. Install Rust from https://rustup.rs and run again." >&2; exit 1; }

# The database container lives as long as the command that postgres-fixture.sh runs.
if [[ "${1:-}" != "--inside" ]]; then
  command -v docker >/dev/null && docker info >/dev/null 2>&1 || { echo "Docker is not running." >&2; exit 1; }
  for port in 4173 4180 4181 4182; do
    if lsof -nP -iTCP:"$port" -sTCP:LISTEN >/dev/null 2>&1; then
      echo "Port $port is busy. Stop what listens there and run again." >&2
      exit 1
    fi
  done
  [[ -d portal/node_modules ]] || npm --prefix portal ci
  exec tools/sdd/postgres-fixture.sh "$root/tools/demo.sh" --inside
fi

data=$(mktemp -d)
pids=()
stop() {
  trap '' INT TERM
  for pid in "${pids[@]:-}"; do [[ -n "$pid" ]] && kill -TERM "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$data"
  echo "Demo stopped."
}
trap stop EXIT
trap 'exit 0' INT TERM

# Fails when a process ends or the address does not answer within the deadline.
wait_for() {
  local url=$1 seconds=$2 i pid
  for ((i = 0; i < seconds; i++)); do
    curl -fsS -m 2 -o /dev/null "$url" 2>/dev/null && return 0
    for pid in "${pids[@]}"; do kill -0 "$pid" 2>/dev/null || { echo "A demo process ended during start." >&2; exit 1; }; done
    sleep 1
  done
  echo "$url did not answer within $seconds s." >&2
  exit 1
}

echo "Building and starting (the first cargo build takes several minutes)..."
OLYMPUS_DEMO=1 node tests/fixtures/poc-agent-run/launch.mjs &
pids+=($!)
wait_for http://127.0.0.1:4181/ready 900
(cd portal && FLUX_DATA_DIR="$data" exec node node_modules/vite/bin/vite.js) &
pids+=($!)
wait_for http://127.0.0.1:4173 60

cat <<'TEXT'

=== Olympus demo is ready ===
Portal:        http://127.0.0.1:4173   (login: demo / flux-demo, read-only: reader / flux-demo)
Control page:  http://127.0.0.1:4181   (identity, confirm release, rollback, Telegram)
Walk-through:  docs/demo.md

1. Sign in to the portal, open the address bar hash #poc (Rust run), press "Sign in" for Olympus core.
2. Press "Start run" on task T-1, open "Open graph", wait for the approval step.
3. Open the approval page, approve, then confirm the release on the control page.
4. Free text: under Quick intake pick "Free text", describe a task, press "Create draft", answer
   the analyst's question ("all data" or "current filters"), then Queue and Start the draft.

Ctrl+C stops everything and removes the database.
TEXT

# Ends when any process ends; `wait -n` is not in the bash of macOS.
while true; do
  for pid in "${pids[@]}"; do kill -0 "$pid" 2>/dev/null || { echo "A demo process ended; stopping." >&2; exit 1; }; done
  sleep 2
done
