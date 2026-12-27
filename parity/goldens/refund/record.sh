#!/bin/bash
# Records refunds.jsonl.gz from a copy of the Go repository. It needs no database.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/recorder/booking/*.go "$1/internal/booking/"
cd "$1"
env -u DATABASE_URL GOARCH=amd64 REFUND_GOLDEN_DIR="$here" \
    go test ./internal/booking -run 'TestParityRefund$' -count=1 -v
