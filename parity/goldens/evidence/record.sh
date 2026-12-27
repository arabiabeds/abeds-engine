#!/bin/bash
# Records what the evidence jobs of the Go service do, in a database of its own: a copy of a test database, which holds the
# tables and nothing else. The properties come from the clone, which is only read. See ../../test-db and ../catalogue.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
sql() { docker exec -i abeds-engine-db psql -U postgres -h 127.0.0.1 -X -q -v ON_ERROR_STOP=1 -c "$1"; }
sql 'DROP DATABASE IF EXISTS abeds_recording'
sql "CREATE DATABASE abeds_recording TEMPLATE ${TEMPLATE:-abeds_test_1}"
trap "sql 'DROP DATABASE abeds_recording'" EXIT
cp "$here"/recorder/*.go "$1/cmd/abeds/"
cd "$1"
# The recorder starts a proxy for the photos. Until then this one, which nobody answers, keeps every request at home.
nowhere=http://127.0.0.1:9
env -u DATABASE_URL HTTP_PROXY=$nowhere HTTPS_PROXY=$nowhere TZ=UTC GOARCH=amd64 EVIDENCE_GOLDEN_DIR="$here" \
    EVIDENCE_CLONE=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
    EVIDENCE_DSN=postgres://postgres@127.0.0.1:5435/abeds_recording \
    go test ./cmd/abeds -run 'TestParityEvidence$' -count=1 -v -timeout 10m
