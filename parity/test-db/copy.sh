#!/bin/bash
# Our own copy of the local development data. It backs up own_portal from the Go service's local
# container, reading only, and restores it into a container of this project.
#
#   ./copy.sh            back up, then restore
#   ./copy.sh FILE.dump  restore an earlier backup
#
# The copy is the template database `abeds_copy`. Work on a clone, never on it:
#   docker exec abeds-engine-db createdb -U postgres -T abeds_copy my_test
#   postgres://postgres@127.0.0.1:5435/my_test
set -euo pipefail
umask 077
SOURCE=abeds-dev-db SOURCE_DB=booking_engine
COPY=abeds-engine-db COPY_DB=${COPY_DB:-abeds_copy}
here=$(cd "$(dirname "$0")" && pwd) backups=$(cd "$(dirname "$0")/../.." && pwd)/storage/backups

source_db() { docker exec -e PGOPTIONS='-c default_transaction_read_only=on' "$SOURCE" "$1" -U postgres -d "$SOURCE_DB" "${@:2}"; }
copy_sql() { docker exec -i "$COPY" psql -U postgres -h 127.0.0.1 -XAtq -v ON_ERROR_STOP=1 "$@"; }
counts() { cat <<'SQL'
SELECT relname || ' ' || (xpath('/row/n/text()', query_to_xml(format('SELECT count(*) AS n FROM own_portal.%I', relname), false, true, '')))[1]
FROM pg_class WHERE relnamespace = 'own_portal'::regnamespace AND relkind = 'r' ORDER BY relname
SQL
}

if [ $# = 0 ]; then
    mkdir -p "$backups"
    dump=$backups/own_portal-$(date -u +%Y%m%dT%H%M%SZ).dump
    source_db pg_dump --schema=own_portal --no-owner --no-acl --format=custom >"$dump.part"
    mv "$dump.part" "$dump"
    source_db psql -XAtqc "$(counts)" >"${dump%.dump}.counts"
else
    dump=$1
fi

"$here/up.sh"
[ -z "$(copy_sql -c "SELECT 1 FROM pg_database WHERE datname = '$COPY_DB'")" ] || { echo "$COPY_DB is already there: drop it first" >&2; exit 1; }
trap 'copy_sql -c "DROP DATABASE IF EXISTS $COPY_DB"; echo "restore failed: nothing kept" >&2' ERR

copy_sql -c "CREATE DATABASE $COPY_DB TEMPLATE template0"
for extension in postgis pg_trgm unaccent; do copy_sql -d "$COPY_DB" -c "CREATE EXTENSION $extension WITH SCHEMA public"; done
docker cp -q "$dump" "$COPY:/tmp/$COPY_DB.dump"
docker exec "$COPY" pg_restore -U postgres -d "$COPY_DB" --no-owner --no-acl --exit-on-error --jobs=6 "/tmp/$COPY_DB.dump"
docker exec "$COPY" rm "/tmp/$COPY_DB.dump"
# pg_restore creates triggers with an empty search path, where IS DISTINCT FROM on a geography
# silently compares bytea. Create that one again with PostGIS in sight and the casts gone.
copy_sql -d "$COPY_DB" <<SQL
SET search_path = own_portal, public;
DO \$\$ DECLARE d text; BEGIN
  SELECT pg_get_triggerdef(oid) INTO STRICT d FROM pg_trigger WHERE tgname = 'destinations_invalidate_polygon_parts';
  DROP TRIGGER destinations_invalidate_polygon_parts ON destinations; EXECUTE replace(d, '::bytea', '');
END \$\$;
SQL
diff "${dump%.dump}.counts" <(copy_sql -d "$COPY_DB" -c "$(counts)")
# Left in the local database by two migrations that were never merged. Without them the copy is at
# the baseline, and `baseline:adopt` accepts it.
copy_sql -d "$COPY_DB" <<SQL
DROP TABLE IF EXISTS client_api_keys;
ALTER TABLE clients DROP COLUMN IF EXISTS tenant_key;
DELETE FROM schema_migrations WHERE file IN ('0086_client_tenant_key.sql', '0100_on_behalf_bookings.sql');
ANALYZE;
SQL
copy_sql -c "ALTER DATABASE $COPY_DB IS_TEMPLATE true"
trap - ERR
echo "$COPY_DB holds $(wc -l <"${dump%.dump}.counts" | tr -d ' ') tables, every row count as in the backup of $(basename "$dump")"
