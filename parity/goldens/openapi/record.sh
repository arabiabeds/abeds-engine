#!/bin/bash
# Records partners.json.gz from a copy of the Go repository. It needs no database.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/recorder/server/*.go "$1/internal/server/"
cd "$1"
env -u DATABASE_URL GOARCH=amd64 OPENAPI_GOLDEN_DIR="$here" \
    go test ./internal/server -run 'TestParityOpenAPI$' -count=1 -v
