#!/bin/bash
# Records views.jsonl.gz from a copy of the Go repository.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/recorder/retail/*.go "$1/internal/retail/"
cd "$1"
env -u DATABASE_URL TZ=UTC GOARCH=amd64 VIEW_GOLDEN_DIR="$here" \
    go test ./internal/retail -run 'TestParityView$' -count=1 -v
