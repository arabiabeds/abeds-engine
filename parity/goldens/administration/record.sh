#!/bin/bash
# Records requests.jsonl.gz from a copy of the Go repository. The clone must exist: see ../catalogue/clone.sh.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/../search/recorder/*.go "$1/internal/search/"
cp "$here"/../search/recorder/avail/*.go "$1/internal/avail/"
cp "$here"/../search/recorder/server/*.go "$here"/../quote/recorder/server/*.go \
    "$here"/../retail_bookings/recorder/server/*.go "$here"/../retail_cancel/recorder/server/*.go \
    "$here"/../retail_cards/recorder/server/*.go "$here"/../retail_mail/recorder/server/*.go \
    "$here"/../back_office/recorder/server/*.go \
    "$here"/../operator/recorder/server/*.go "$here"/recorder/server/*.go "$1/internal/server/"
cp "$here"/../quote/recorder/booking/*.go "$1/internal/booking/"
cp "$here"/../retail_mail/recorder/retail/*.go "$1/internal/retail/"
# The tests live at this moment.
date -u +%FT%TZ >"$here/recorded_at"
cd "$1"
# Nothing here talks to a supplier. If something did, it would not get far.
env -u DATABASE_URL HTTP_PROXY=http://127.0.0.1:9 HTTPS_PROXY=http://127.0.0.1:9 TZ=UTC GOARCH=amd64 \
    OPERATOR_GOLDEN_DIR="$here/../operator" CATALOGUE_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
    go test ./internal/server -run 'TestParityAdministration' -count=1 -v -timeout 30m
