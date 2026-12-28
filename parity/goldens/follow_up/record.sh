#!/bin/bash
# Records follow_ups.jsonl.gz from a copy of the Go repository. The clone must exist: see
# ../catalogue/clone.sh.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/../search/recorder/*.go "$1/internal/search/"
cp "$here"/../search/recorder/avail/*.go "$1/internal/avail/"
cp "$here"/../search/recorder/server/*.go "$here"/../quote/recorder/server/*.go "$here"/recorder/server/*.go \
    "$1/internal/server/"
cp "$here"/../quote/recorder/booking/*.go "$1/internal/booking/"
cd "$1"
env -u DATABASE_URL GOARCH=amd64 FOLLOW_UP_GOLDEN_DIR="$here" \
    CATALOGUE_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
    go test ./internal/server -run 'TestParityFollowUp$' -count=1 -v -timeout 60m
