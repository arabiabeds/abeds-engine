#!/bin/bash
# Makes the database the catalogue goldens are recorded and checked against: a clone of our own copy
# (`parity/test-db`), with the rows of setup.sql and ../content/setup.sql on top. It replaces an
# earlier clone.
#
#   ./clone.sh          about 1.4 GB, in the test container only
set -euo pipefail
cd "$(dirname "$0")"
name=abeds_catalogue
sql() { docker exec -i abeds-engine-db psql -U postgres -h 127.0.0.1 -Xqt -v ON_ERROR_STOP=1 "$@"; }
sql -c "DROP DATABASE IF EXISTS $name" -c "CREATE DATABASE $name TEMPLATE abeds_copy"
sql -d "$name" -1 <clock.sql
sql -d "$name" -1 <setup.sql
sql -d "$name" -1 <../content/setup.sql
sql -d "$name" -c ANALYZE
# Some reads take the first rows that come and say nothing about their order. It must not change until the next clone:
# not with a second worker, not with the place another scan has just reached, and not with new statistics, which lead to
# other plans.
sql -c "ALTER DATABASE $name SET max_parallel_workers_per_gather = 0" \
    -c "ALTER DATABASE $name SET synchronize_seqscans = off"
sql -d "$name" -At -c "SELECT format('ALTER TABLE %s SET (autovacuum_enabled = false);', c.oid::regclass)
    FROM pg_class c WHERE c.relnamespace = 'own_portal'::regnamespace AND c.relkind = 'r'" | sql -d "$name"
echo "$name is ready"
