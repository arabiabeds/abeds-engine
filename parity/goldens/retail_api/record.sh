#!/bin/bash
# Records bookings.jsonl.gz and change.jsonl.gz from a copy of the Go repository. The clone must exist: see
# ../catalogue/clone.sh.
#
#   ./record.sh <copy of the Go repository> [bookings|change]
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/../search/recorder/*.go "$1/internal/search/"
cp "$here"/../search/recorder/avail/*.go "$1/internal/avail/"
cp "$here"/../search/recorder/server/*.go "$here"/../quote/recorder/server/*.go \
    "$here"/../retail_bookings/recorder/server/*.go "$here"/../retail_cancel/recorder/server/*.go \
    "$here"/../retail_cards/recorder/server/*.go "$here"/../retail_mail/recorder/server/*.go \
    "$here"/recorder/server/*.go "$1/internal/server/"
cp "$here"/../quote/recorder/booking/*.go "$1/internal/booking/"
cp "$here"/../retail_mail/recorder/retail/*.go "$1/internal/retail/"
cd "$1"
for part in ${2:-bookings change}; do
    # The tests live at this moment.
    date -u +%FT%TZ >"$here/$part.recorded_at"
    env -u DATABASE_URL TZ=UTC GOARCH=amd64 RETAIL_API_GOLDENS="$here/.." RETAIL_BOOKINGS_GOLDENS="$here/.." \
        CATALOGUE_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
        go test ./internal/server -run "TestParityRetailAPI_$part\$" -count=1 -v -timeout 60m
done
