#!/bin/bash
# Records agencies.jsonl.gz from a copy of the Go repository. The clone must exist: see
# ../catalogue/clone.sh.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/recorder/retail/*.go "$1/internal/retail/"
cd "$1"
env -u DATABASE_URL TZ=UTC GOARCH=amd64 AGENCIES_GOLDEN_DIR="$here" \
    CATALOGUE_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
    go test ./internal/retail -run 'TestParityAgencies$' -count=1 -v -timeout 60m
