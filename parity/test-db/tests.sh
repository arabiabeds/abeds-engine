#!/bin/bash
# The arguments that make `cargo test --workspace` run only the tests that need the copy of the data, or only the others:
# tests.sh with|without. A test that needs it says so at its top.
set -euo pipefail
cd "$(dirname "$0")/../.."
case ${1:-} in with | without) ;; *) echo "usage: tests.sh with|without" >&2; exit 2 ;; esac

with=() without=()
for file in tests/*.rs crates/*/tests/*.rs crates/*/tests/*/main.rs; do
    name=${file%/main.rs} name=$(basename "$name" .rs)
    if grep -q '^//!.*abeds_catalogue' "$file"; then with+=("$name"); else without+=("$name"); fi
done
# Cargo takes a name for the tests of every package that have it.
both=$(comm -12 <(printf '%s\n' "${with[@]}" | sort -u) <(printf '%s\n' "${without[@]}" | sort -u))
[ -z "$both" ] || { echo "these names are on both sides, rename one of each: $both" >&2; exit 1; }
[ "$1" = with ] && names=("${with[@]}") || names=("${without[@]}")
printf '%s\n' "${names[@]}" | sort -u | sed 's/^/--test /' | paste -sd' ' -
