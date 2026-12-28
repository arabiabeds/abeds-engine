#!/bin/bash
# Records what a job of the Go matching does with the catalogue of the clone. It merges for real, so it works on a database
# of its own, a copy of the clone, and drops it afterwards. That needs about 2 GB. The clone must exist: see
# ../catalogue/clone.sh.
#
#   ./record.sh <copy of the Go repository> hotels|destinations|rooms                 into the folder of the job
#   ./record.sh <copy of the Go repository> hotels|destinations|rooms <directory>     the whole catalogue, into that directory
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
folder="$here/$2"
name=abeds_matching_run
sql() { docker exec -i abeds-engine-db psql -U postgres -h 127.0.0.1 -Xqt -v ON_ERROR_STOP=1 "$@"; }
rm -rf "$1/cmd/parity-matching-run"
cp -R "$here/recorder/cmd/parity-matching-run" "$1/cmd/"
"$here/recorder/same-order.sh" "$1"
sql -c "DROP DATABASE IF EXISTS $name" -c "CREATE DATABASE $name TEMPLATE abeds_catalogue"
trap 'sql -c "DROP DATABASE $name"' EXIT
sql -d "$name" -1 <"$folder/setup.sql"
sql -d "$name" -c ANALYZE
arguments=("$2" "${3:-$folder}")
if [ $# -lt 3 ] && [ -f "$folder/sample.sql" ]; then arguments+=(sample.sql); fi
cd "$1"
# Nothing here talks to anybody else. If something did, it would not get far.
env -u DATABASE_URL HTTP_PROXY=http://127.0.0.1:9 HTTPS_PROXY=http://127.0.0.1:9 TZ=UTC GOARCH=amd64 \
    MATCHING_RUN_QUERIES="$folder" MATCHING_RUN_DSN="postgres://postgres@127.0.0.1:5435/$name" \
    go run ./cmd/parity-matching-run "${arguments[@]}"
