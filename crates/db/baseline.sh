#!/bin/sh
# Write database/schema/postgres-schema.sql from a database that has every Go migration.
#
#   ./baseline.sh postgres://user@host/database
#
# `schema:dump` is not used: it dumps every schema of the database, and ours is shared.
set -eu
cd "$(dirname "$0")"
source=$1
seeds="adapters fx_rates markup_rules organization_modules organizations retail_settings suppliers
       tax_name_mappings tax_supplier_notices tax_types schema_migrations"
baseline=0000_00_00_000000_own_portal_baseline

# \restrict guards are for restoring untrusted dumps, and older psql versions refuse them.
clean() { sed -e '/^\\restrict /d' -e '/^\\unrestrict /d'; }

out=database/schema/postgres-schema.sql
{
    for extension in postgis pg_trgm unaccent; do
        echo "CREATE EXTENSION IF NOT EXISTS $extension WITH SCHEMA public;"
    done
    pg_dump --dbname="$source" --no-owner --no-acl --schema-only --schema=own_portal --exclude-table=own_portal.migrations | clean
    set --
    for table in $seeds; do set -- "$@" "--table=own_portal.$table"; done
    pg_dump --dbname="$source" --no-owner --no-acl --data-only "$@" | clean
    # pg_dump empties the search path, so this trigger's IS DISTINCT FROM finds no geography
    # operator and silently compares bytea instead. Create it again with PostGIS in sight.
    echo "SET search_path = own_portal, public;"
    echo "DROP TRIGGER destinations_invalidate_polygon_parts ON own_portal.destinations;"
    psql "$source" -XAtqc "SELECT pg_get_triggerdef(oid) || ';' FROM pg_trigger
        WHERE tgname = 'destinations_invalidate_polygon_parts'"
    cat <<SQL
CREATE TABLE own_portal.migrations (
    id serial PRIMARY KEY, migration varchar(255) NOT NULL UNIQUE, batch integer NOT NULL);
INSERT INTO own_portal.migrations (migration, batch) VALUES ('$baseline', 1);
SQL
} > "$out"
wc -l "$out"
