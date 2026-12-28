#!/bin/bash
# Records reads.jsonl.gz from a copy of the Go repository. The clone must exist: see clone.sh.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here/recorder/catalogue_parity_test.go" "$1/internal/db/"
cd "$1"
env -u DATABASE_URL CATALOGUE_GOLDEN_DIR="$here" CATALOGUE_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
    go test ./internal/db -run TestParityCatalogue -count=1 -v
