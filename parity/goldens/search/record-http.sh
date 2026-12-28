#!/bin/bash
# Records http.jsonl.gz and grpc.jsonl.gz from a copy of the Go repository. The clone must exist: see
# ../catalogue/clone.sh.
#
#   ./record-http.sh <copy of the Go repository> [name of one test]
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/recorder/*.go "$1/internal/search/"
cp "$here"/recorder/avail/*.go "$1/internal/avail/"
cp "$here"/recorder/server/*.go "$1/internal/server/"
cp "$here"/recorder/grpc/*.go "$1/internal/grpcadapter/"
cd "$1"
env -u DATABASE_URL GOARCH=amd64 SEARCH_GOLDEN_DIR="$here" \
    CATALOGUE_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue \
    go test ./internal/server ./internal/grpcadapter -run "${2:-TestParitySearch}" -count=1 -v
