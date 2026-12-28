#!/bin/bash
# Starts the PostgreSQL of the tests, and makes it when there is none yet. Only this computer reaches it. The tests that
# need the copy of the data as well get that from copy.sh.
set -euo pipefail
DB=abeds-engine-db PORT=5435 IMAGE=postgis/postgis:17-3.5

# Tests rebuild their databases side by side, and one rebuild locks every table: hence the lock setting.
docker container inspect "$DB" >/dev/null 2>&1 || docker run -d --name "$DB" -p "127.0.0.1:$PORT:5432" -v "$DB:/var/lib/postgresql/data" \
    -e POSTGRES_HOST_AUTH_METHOD=trust --platform linux/amd64 "$IMAGE" -c fsync=off -c full_page_writes=off \
    -c max_locks_per_transaction=1024 -c max_connections=300 >/dev/null
docker start "$DB" >/dev/null
sql() { docker exec "$DB" psql -U postgres -h 127.0.0.1 -Xq "$@"; }
until sql -c 'SELECT' >/dev/null 2>&1; do sleep 0.5; done
# On the role, not on a database: a clone does not inherit the settings of its template.
sql -c 'ALTER ROLE postgres SET search_path = own_portal, public'
