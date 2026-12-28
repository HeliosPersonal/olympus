#!/bin/sh
# Writes one encrypted backup set: the database dump first, the artifact files second (ARCH-31).
# Never prints the database URL or the password.
# --bootstrap backs up the empty olympus schema of a first install, before the migration ledger.
set -euo pipefail

: "${OLYMPUS_BACKUP_DATABASE_URL:?is required}"
: "${OLYMPUS_BACKUP_AGE_RECIPIENT:?is required}"
: "${OLYMPUS_ARTIFACT_ROOT:?is required}"
: "${OLYMPUS_BACKUP_ROOT:?is required}"
keep=${OLYMPUS_BACKUP_KEEP:-7}
export PGCONNECT_TIMEOUT="${PGCONNECT_TIMEOUT:-10}"

fail() {
    echo "backup: $1" >&2
    exit 1
}

bootstrap=no
case "$#:${1:-}" in
    0:) ;;
    1:--bootstrap) bootstrap=yes ;;
    *) fail "the only argument is --bootstrap" ;;
esac

case "$keep" in
    '' | *[!0-9]*) fail "OLYMPUS_BACKUP_KEEP must be a positive integer" ;;
esac
[ "$keep" -ge 1 ] || fail "OLYMPUS_BACKUP_KEEP must be a positive integer"

query() {
    psql -X -w -Atq -v ON_ERROR_STOP=1 -d "$OLYMPUS_BACKUP_DATABASE_URL" -c "$1"
}

errors=$(mktemp)
# with_slot <command...>: the role has a connection limit, so a command waits up to a minute for a
# free connection. Every other failure returns at once, with the message in $errors.
with_slot() {
    tries=0
    until "$@" 2>"$errors"; do
        grep -q 'too many connections' "$errors" && [ "$tries" -lt 60 ] || return 1
        tries=$((tries + 1))
        sleep 1
    done
}

# libpq can echo parts of a malformed URL, so its message is not shown here.
role=$(with_slot query 'select current_user') || fail "cannot connect to the database"
[ "$role" = olympus_backup ] || fail "the database role must be olympus_backup"

# Every object of a schema depends on it in pg_depend; default privileges are settings, not objects.
schema_state() {
    query "select case
        when to_regnamespace('olympus') is null then 'missing'
        when exists (select 1 from pg_depend
            where refclassid = 'pg_namespace'::regclass and refobjid = to_regnamespace('olympus')
                and classid <> 'pg_default_acl'::regclass) then 'nonempty'
        else 'empty' end"
}
if [ "$bootstrap" = yes ]; then
    state=$(with_slot schema_state) || { cat "$errors" >&2; fail "cannot inspect the schema"; }
    [ "$state" = empty ] || fail "--bootstrap needs an empty olympus schema, found: $state"
fi

epoch=$(date -u +%s)
set_id=$(date -u -d "@$epoch" +%Y%m%dT%H%M%SZ)
created_at=$(date -u -d "@$epoch" +%Y-%m-%dT%H:%M:%SZ)
sets="$OLYMPUS_BACKUP_ROOT/sets"
latest="$OLYMPUS_BACKUP_ROOT/LATEST.json"
final="$sets/$set_id"
partial="$final.partial"

mkdir -p "$sets"
# A run that was killed leaves its directory behind; a younger one may still be writing.
find "$sets" -mindepth 1 -maxdepth 1 -type d -name '*.partial' -mmin +1440 -exec rm -rf {} +
[ ! -e "$final" ] || fail "set $set_id already exists"
mkdir "$partial" || fail "set $set_id is already being written"

published=no
cleanup() {
    if [ "$published" = no ]; then
        rm -rf "$partial" "$latest.tmp"
        # Set only after this run renamed its own directory.
        [ -z "${renamed:-}" ] || rm -rf "$final"
    fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

# encrypt <file>: encrypts stdin into the set and keeps the hash of the written stream.
encrypt() {
    age -r "$OLYMPUS_BACKUP_AGE_RECIPIENT" | tee "$partial/$1" | sha256sum | cut -d ' ' -f 1 >"$partial/$1.sha256"
}

# verified <file>: prints the manifest entry once the file on disk matches the stream.
verified() {
    written=$(cat "$partial/$1.sha256")
    stored=$(sha256sum <"$partial/$1" | cut -d ' ' -f 1)
    bytes=$(($(wc -c <"$partial/$1")))
    [ "$written" = "$stored" ] && [ "$bytes" -gt 0 ] || fail "$1 does not match what was written"
    rm "$partial/$1.sha256"
    printf '{"file":"%s","bytes":%s,"sha256":"%s"}' "$1" "$bytes" "$stored"
}

dump() {
    pg_dump -w --format=custom -d "$OLYMPUS_BACKUP_DATABASE_URL" | encrypt db.dump.age
}
schema_version() {
    query 'select coalesce(max(version), 0) from olympus._sqlx_migrations where success'
}

# The URL connected above, so the messages below carry no part of it.
with_slot dump || { cat "$errors" >&2; fail "the database dump failed"; }
tar -C "$OLYMPUS_ARTIFACT_ROOT" -cf - objects | encrypt artifacts.tar.age
schema=0
if [ "$bootstrap" = no ]; then
    schema=$(with_slot schema_version) || { cat "$errors" >&2; fail "cannot read the schema version"; }
fi

db_dump=$(verified db.dump.age)
artifacts=$(verified artifacts.tar.age)
verified_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
printf '{"schema_version":1,"set_id":"%s","created_at":"%s","verified_at":"%s","db_dump":%s,"artifacts":%s,"schema_version_max":%s,"encryption":"age"}\n' \
    "$set_id" "$created_at" "$verified_at" "$db_dump" "$artifacts" "$schema" >"$partial/manifest.json"

# The files reach the disk before the set gets its name, and the name before LATEST.json names it.
sync "$partial/db.dump.age" "$partial/artifacts.tar.age" "$partial/manifest.json" "$partial"
mv "$partial" "$final"
renamed=yes
sync "$sets"
cp "$final/manifest.json" "$latest.tmp"
sync "$latest.tmp"
mv "$latest.tmp" "$latest"
published=yes
sync "$OLYMPUS_BACKUP_ROOT"

# Keeps this set and the newest KEEP-1 others; set identifiers sort by time.
ls -1 "$sets" | grep -E '^[0-9]{8}T[0-9]{6}Z$' | grep -v -x "$set_id" | sort -r | tail -n "+$keep" |
    while read -r old; do
        rm -rf "${sets:?}/$old"
    done || true
echo "backup: wrote set $set_id"
