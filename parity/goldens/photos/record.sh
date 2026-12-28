#!/bin/bash
# Records photos.json, and the picture for a photo that is not there, from a copy of the Go repository.
#
#   ./record.sh <copy of the Go repository>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here"/recorder/*.go "$1/internal/imagecdn/"
cd "$1"
PHOTOS_GOLDEN_DIR="$here" PHOTOS_PLACEHOLDER="$here/../../../crates/photos/src/placeholder.png" \
    go test ./internal/imagecdn -run 'TestRecordPhotos$' -count=1
