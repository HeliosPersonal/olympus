#!/bin/sh
# shellcheck shell=busybox
# Writes one encrypted backup set: the database dump first, the artifact files second (ARCH-31).
# Never prints the database URL or the password.
# --bootstrap backs up the empty olympus schema of a first install, before the migration ledger.
# OLYMPUS_BACKUP_AZURE_SAS_URL, when set, also copies the set to one of three Azure Blob slots.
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

# The value is a credential: no message carries any part of it.
sas_url=${OLYMPUS_BACKUP_AZURE_SAS_URL:-}
require_azure=${OLYMPUS_BACKUP_REQUIRE_AZURE:-0}
case "$require_azure" in 0 | 1) ;; *) fail "OLYMPUS_BACKUP_REQUIRE_AZURE must be 0 or 1" ;; esac
[ "$require_azure" != 1 ] || [ -n "$sas_url" ] || fail "Azure backup requires a container SAS URL"
[ "$require_azure" != 1 ] || [ ! -e "$OLYMPUS_BACKUP_ROOT/.azure-slot-uncertain" ] || fail "Azure slot requires owner reconciliation"
invalid_sas_url() {
    fail "OLYMPUS_BACKUP_AZURE_SAS_URL is not a valid container SAS URL"
}
if [ -n "$sas_url" ]; then
    # These characters could end or escape the quoted value in the curl config.
    case "$sas_url" in
        *[[:space:][:cntrl:]]* | *'"'* | *\\* | *'#'*) invalid_sas_url ;;
        *\?*) ;;
        *) invalid_sas_url ;;
    esac
    case "$sas_url" in
        https://*) ;;
        http://*)
            # Plain HTTP is for a local endpoint only, so the whole authority must be one.
            authority=${sas_url#http://}
            authority=${authority%%[/?]*}
            case "${authority#*:}" in
                "$authority") ;;
                '' | *[!0-9]*) invalid_sas_url ;;
            esac
            case "${authority%%:*}" in
                host.docker.internal | 127.0.0.1 | localhost) ;;
                *) invalid_sas_url ;;
            esac
            ;;
        *) invalid_sas_url ;;
    esac
fi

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
[ "$require_azure" = 1 ] || published=yes
publish_latest() {
    cp "$final/manifest.json" "$latest.tmp"
    sync "$latest.tmp"
    mv "$latest.tmp" "$latest"
    published=yes
    sync "$OLYMPUS_BACKUP_ROOT"
}
# Existing local-only callers keep their original publication behavior. In Azure-required mode,
# the migration gate must not see the new marker until the remote set is verified.
[ "$require_azure" = 1 ] || publish_latest

# Retain the prior gate input until the required Azure copy is verified.
prune_sets() {
    # Keeps this set and the newest KEEP-1 others; set identifiers sort by time.
    # shellcheck disable=SC2010 # the names are filtered to set identifiers
    ls -1 "$sets" | grep -E '^[0-9]{8}T[0-9]{6}Z$' | grep -v -x "$set_id" | sort -r | tail -n "+$keep" |
        while read -r old; do
            rm -rf "${sets:?}/$old"
        done || true
}
[ "$require_azure" = 1 ] || prune_sets
echo "backup: wrote set $set_id"

[ -n "$sas_url" ] || exit 0

# blob_request <blob> <curl option...>: prints the HTTP status, 000 without one. The URL goes to
# curl on stdin and the messages of curl are dropped, because both can carry the SAS.
blob_request() {
    blob=$1
    shift
    base=${sas_url%%\?*}
    printf 'url = "%s/%s?%s"\n' "${base%/}" "$blob" "${sas_url#*\?}" |
        curl -q --config - --globoff --silent --connect-timeout 10 \
            --speed-limit 1 --speed-time 300 --write-out '%{http_code}' "$@" 2>/dev/null ||
        true
}

# Every slot is read before any write: an unidentified copy is never overwritten.
body=$(mktemp)
slots=
for slot in 0 1 2; do
    : >"$body"
    code=$(blob_request "slot-$slot/manifest.json" --output "$body")
    held=
    case "$code" in
        200) held=$(sed -n 's/.*"set_id":"\([0-9]\{8\}T[0-9]\{6\}Z\)".*/\1/p' "$body") ;;
        404) held=0 ;;
    esac
    [ -n "$held" ] || fail "cannot read slot-$slot: HTTP $code"
    slots="$slots$held $slot
"
done
# An empty slot counts as 0, so it sorts before every set_id; equal entries sort by slot number.
target=$(printf '%s' "$slots" | sort | sed -n '1s/.* /slot-/p')

# One Put Blob takes at most 5000 MiB. Checked before the first write, so a set that cannot be
# copied completely does not damage a slot.
for file in db.dump.age artifacts.tar.age; do
    [ "$(($(wc -c <"$final/$file")))" -le 5242880000 ] || fail "$file is too large for one upload"
done

# Verify the ciphertext before committing the slot manifest. A failed transfer keeps the old
# manifest in place, so the next run selects the same slot instead of rotating through good slots.
if [ "$require_azure" = 1 ]; then
    readback=$(mktemp "$OLYMPUS_BACKUP_ROOT/.azure-readback.XXXXXX")
    trap 'rm -f "$readback"; cleanup' EXIT
    for file in db.dump.age artifacts.tar.age; do
        code=$(blob_request "$target/$file" --output /dev/null \
            --header 'x-ms-blob-type: BlockBlob' --upload-file "$final/$file")
        [ "$code" = 201 ] || fail "upload of $file to $target failed: HTTP $code"
        code=$(blob_request "$target/$file" --output "$readback")
        [ "$code" = 200 ] || fail "Azure verification failed for $file: HTTP $code"
        cmp -s "$final/$file" "$readback" || fail "Azure verification mismatch for $file"
    done
    # An interrupted or ambiguous manifest PUT may have committed. Keep a durable interlock
    # until readback is verified, so later runs cannot rotate through other good slots.
    printf '%s %s\n' "$target" "$set_id" >"$OLYMPUS_BACKUP_ROOT/.azure-slot-uncertain"
    sync "$OLYMPUS_BACKUP_ROOT/.azure-slot-uncertain" "$OLYMPUS_BACKUP_ROOT"
    code=$(blob_request "$target/manifest.json" --output /dev/null \
        --header 'x-ms-blob-type: BlockBlob' --upload-file "$final/manifest.json")
    [ "$code" = 201 ] || fail "upload of manifest.json to $target failed: HTTP $code"
    code=$(blob_request "$target/manifest.json" --output "$readback")
    [ "$code" = 200 ] || fail "Azure verification failed for manifest.json: HTTP $code"
    cmp -s "$final/manifest.json" "$readback" || fail "Azure verification mismatch for manifest.json"
    rm -f "$readback"
    publish_latest
    rm -f "$OLYMPUS_BACKUP_ROOT/.azure-slot-uncertain"
    sync "$OLYMPUS_BACKUP_ROOT"
    prune_sets
    echo "backup: verified Azure set $set_id in $target"
else
    for file in db.dump.age artifacts.tar.age manifest.json; do
        code=$(blob_request "$target/$file" --output /dev/null \
            --header 'x-ms-blob-type: BlockBlob' --upload-file "$final/$file")
        [ "$code" = 201 ] || fail "upload of $file to $target failed: HTTP $code"
    done
    echo "backup: copied set $set_id to $target"
fi
