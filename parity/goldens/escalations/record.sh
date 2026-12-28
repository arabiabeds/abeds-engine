#!/bin/bash
# Records rounds.jsonl.gz from a copy of the Go repository, in a database of its own: a copy of a test database, which
# holds the tables and nothing else. See ../../test-db.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
sql() { docker exec -i abeds-engine-db psql -U postgres -h 127.0.0.1 -X -q -v ON_ERROR_STOP=1 -c "$1"; }
sql 'DROP DATABASE IF EXISTS abeds_recording'
sql 'CREATE DATABASE abeds_recording TEMPLATE abeds_test_1'
trap "sql 'DROP DATABASE abeds_recording'" EXIT
cp "$here"/recorder/*.go "$1/internal/incidents/"
cd "$1"
env -u DATABASE_URL TZ=UTC GOARCH=amd64 ESCALATIONS_GOLDEN_DIR="$here" \
    ESCALATIONS_DSN=postgres://postgres@127.0.0.1:5435/abeds_recording \
    go test ./internal/incidents -run 'TestParityEscalations$' -count=1 -v -timeout 10m
