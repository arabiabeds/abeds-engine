#!/bin/bash
# Records pipeline.jsonl.gz from a copy of the Go repository. The clone must exist: see
# ../catalogue/clone.sh.
#
#   ./record-pipeline.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/recorder/*.go "$1/internal/search/"
cp "$here"/recorder/avail/*.go "$1/internal/avail/"
cd "$1"
env -u DATABASE_URL GOARCH=amd64 SEARCH_GOLDEN_DIR="$here" \
    CATALOGUE_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
    go test ./internal/search -run TestParityPipeline -count=1 -v
