#!/bin/bash
# Records what the Go service makes of the hotel list of a supplier. It only reads the clone: see ../catalogue.
#
#   ./record.sh <copy of the Go repository>
#
# HOTEL_LIST_EVERY=1 takes the whole reference list and not every fifth hotel, and HOTEL_LIST_GOLDEN_DIR another directory
# to write into. It needs a settings.json.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/recorder/*.go "$1/internal/suppliermap/"
cd "$1"
env -u DATABASE_URL TZ=UTC GOARCH=amd64 HOTEL_LIST_EVERY="${HOTEL_LIST_EVERY:-5}" \
    HOTEL_LIST_GOLDEN_DIR="${HOTEL_LIST_GOLDEN_DIR:-$here}" \
    HOTEL_LIST_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
    go test ./internal/suppliermap -run 'TestParityHotelList$' -count=1 -v -timeout 20m
