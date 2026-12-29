#!/bin/sh
# shellcheck shell=busybox
# Restores one backup set into an empty database and an empty artifact root.
set -euo pipefail

usage() {
    cat <<'HELP'
Usage: restore.sh <set_dir> <admin_database_url> <artifact_root>
OLYMPUS_BACKUP_AGE_IDENTITY names the age identity file.

Recovery order:
 1. Stop writes.
 2. Take the set named by LATEST.json. Without the local sets, download manifest.json,
    db.dump.age and artifacts.tar.age of one Azure Blob slot (slot-0, slot-1 or slot-2) into a
    directory; pick the slot whose manifest.json has the newest set_id.
    Keep the backup job suspended until the restore is verified, and download all three slots
    first: a run against an empty database would overwrite the oldest real copy.
 3. Run ensure_roles on a fresh PostgreSQL and create an empty database.
 4. Run restore.sh into that database and an empty artifact root.
 5. Run bootstrap_database.
 6. Run `olympus-migrate up` if newer migrations exist.
 7. Verify every artifact (a missing file is allowed only for an expired transcript or
    bundle) and the latest audit checkpoint.
HELP
}

fail() {
    echo "restore: $1" >&2
    exit 1
}

if [ "${1:-}" = --help ]; then
    usage
    exit 0
fi
if [ $# -ne 3 ]; then
    usage >&2
    exit 2
fi
: "${OLYMPUS_BACKUP_AGE_IDENTITY:?is required}"
set_dir=$1
url=$2
root=$3
export PGCONNECT_TIMEOUT="${PGCONNECT_TIMEOUT:-10}"

# libpq can echo parts of a malformed URL, so its message is not shown. The URL is valid after this.
psql -X -w -Atq -d "$url" -c 'select 1' >/dev/null 2>&1 || fail "cannot connect to the database"

for name in db_dump:db.dump.age artifacts:artifacts.tar.age; do
    file=${name#*:}
    # psql reads the manifest as JSON; the variable is quoted by psql itself.
    want=$(echo "select :'manifest'::jsonb -> '${name%:*}' ->> 'sha256'" |
        psql -X -w -Atq -v ON_ERROR_STOP=1 -v manifest="$(cat "$set_dir/manifest.json")" -d "$url")
    got=$(sha256sum <"$set_dir/$file" | cut -d ' ' -f 1)
    [ "$want" = "$got" ] || fail "$file does not match the manifest"
done

mkdir -p "$root"
# A freshly formatted volume carries lost+found.
# shellcheck disable=SC2010,SC2143 # only an exact lost+found entry is ignored
[ -z "$(ls -A "$root" | grep -v -x 'lost+found')" ] || fail "the artifact root is not empty"

age -d -i "$OLYMPUS_BACKUP_AGE_IDENTITY" "$set_dir/db.dump.age" |
    pg_restore -w --exit-on-error --single-transaction -d "$url"
age -d -i "$OLYMPUS_BACKUP_AGE_IDENTITY" "$set_dir/artifacts.tar.age" |
    tar -C "$root" -xf -

version=$(echo "select :'manifest'::jsonb ->> 'schema_version_max'" |
    psql -X -w -Atq -v ON_ERROR_STOP=1 -v manifest="$(cat "$set_dir/manifest.json")" -d "$url")
if [ "$version" = 0 ]; then
    # A first-install set: the schema exists with no objects, so no ledger and no artifact table.
    empty=$(psql -X -w -Atq -v ON_ERROR_STOP=1 -d "$url" -c "select to_regnamespace('olympus') is not null
        and not exists (select 1 from pg_depend
            where refclassid = 'pg_namespace'::regclass and refobjid = to_regnamespace('olympus')
                and classid <> 'pg_default_acl'::regclass)")
    [ "$empty" = t ] || fail "a version 0 set must restore an empty olympus schema"
    [ -d "$root/objects" ] && [ -z "$(ls -A "$root/objects")" ] ||
        fail "a version 0 set must restore an empty objects directory"
    rows=0
else
    rows=$(psql -X -w -Atq -v ON_ERROR_STOP=1 -d "$url" -c 'select count(*) from olympus.artifact')
fi
files=$(($(find "$root/objects" -type f | wc -l)))
printf '{"event":"restored","rows":%s,"files":%s}\n' "$rows" "$files"
