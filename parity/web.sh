#!/bin/bash
# Takes over the pages of the Go service and what developers of partners download, at the commit the code here was
# written from. Reads the repository only.
#
#   ./parity/web.sh ../booking-engine [ref, default the base of go-sources.txt]
set -euo pipefail
export GIT_OPTIONAL_LOCKS=0
go=$(cd "${1:?path of the Go repository}" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
ref=${2:-$(awk '$1 == "base" { print $2 }' "$here/go-sources.txt")}
resources=$here/../resources
taken=$(mktemp -d)
trap 'rm -r "$taken"' EXIT
git -C "$go" archive "$ref" web postman sdk/dotnet docs/openapi.json | tar -x -C "$taken"

rsync -a --delete --exclude README.md --exclude BRAND.md --exclude package.json "$taken/web/" "$resources/web/"
mkdir -p "$resources/developer/postman" "$resources/developer/dotnet"
cp "$taken/docs/openapi.json" "$resources/developer/openapi.json"
rsync -a --delete --exclude README.md "$taken/postman/" "$resources/developer/postman/"
rsync -a --delete "$taken/sdk/dotnet/" "$resources/developer/dotnet/"
for folder in web developer; do
    echo "$folder: $(find "$resources/$folder" -type f | wc -l | tr -d ' ') files of ${ref:0:9}"
done
