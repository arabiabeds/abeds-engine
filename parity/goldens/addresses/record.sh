#!/bin/bash
# Writes down every address that the Go service answers at, for `tests/pages.rs`. Its screens are not among them: Go serves
# those by the beginning of their address. Reads the repository only.
#
#   ./record.sh <path of the Go repository>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
find "$1/internal/server" "$1/internal/retail" -name '*.go' ! -name '*_test.go' -print0 |
    xargs -0 grep -hv '^[[:space:]]*//' |
    grep -oE '"(GET|POST|PUT|PATCH|DELETE) /[^"]*"' | tr -d '"' | LC_ALL=C sort -u >"$here/addresses.txt"
wc -l "$here/addresses.txt"
