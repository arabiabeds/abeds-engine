#!/bin/bash
# What changed in the Go service since the code here was written from it. Reads the repository only.
#
#   ./go-changes.sh ../../booking-engine [ref, default origin/main]
#
# Exit 1 when a ported part changed. Port the change, record its goldens again, then move `base`.
# Exit 2 when GitHub has commits that the repository has not fetched yet: what is missing there cannot be compared.
set -euo pipefail
export GIT_OPTIONAL_LOCKS=0
go=$(cd "${1:?path of the Go repository}" && pwd); ref=${2:-origin/main}
sources=$(cd "$(dirname "$0")" && pwd)/go-sources.txt
base=$(awk '$1 == "base" { print $2 }' "$sources")
if [[ $ref == origin/* ]]; then
    newest=$(git -C "$go" ls-remote origin "refs/heads/${ref#origin/}" | cut -f1)
    if [ "$newest" != "$(git -C "$go" rev-parse "$ref")" ]; then
        echo "GitHub has a newer $ref (${newest:0:9}). Run \`git fetch\` in $go first."
        exit 2
    fi
fi
from=$(git -C "$go" merge-base "$base" "$ref")
echo "$(git -C "$go" rev-list --count "$from..$ref") commits on $ref since ${base:0:9}, last $(git -C "$go" log -1 --format=%cs "$ref")"
changed=0
while read -r part paths; do
    case $part in '' | '#'* | base) continue ;; esac
    read -ra paths <<<"$paths"
    files=$(git -C "$go" diff --stat=120 "$from" "$ref" -- "${paths[@]}" ':!*_test.go' ':!*/testdata/*')
    [ -n "$files" ] || { echo "same     $part"; continue; }
    changed=1
    echo "CHANGED  $part"; sed '$d; s/^/           /' <<<"$files"
    git -C "$go" log --no-merges --format='           %h %s' "$from..$ref" -- "${paths[@]}"
done <"$sources"
exit $changed
