#!/bin/sh
# Export Overture Places lodging records, one CSV per country, for
# `evidence:import-places FILE`. `evidence:find-places` then finds the one that
# each property is.
#
#   scripts/overture/export-lodging.sh <release> <out dir> <ISO2> [ISO2 ...]
#
#   e.g. scripts/overture/export-lodging.sh 2026-11-18.0 data/overture SA AE
#
# The latest release is the last prefix of
#   curl -s "https://overturemaps-us-west-2.s3.us-west-2.amazonaws.com/?list-type=2&prefix=release/&delimiter=/"
# Open data, no account: DuckDB reads the public bucket anonymously. It runs in
# a throwaway python:3.12-slim container (pip install duckdb); nothing is
# installed on the host. Countries without a built-in bbox (export_lodging.py
# BBOXES) take BBOX=xmin,ymin,xmax,ymax from the environment.
set -eu
release="${1:?usage: export-lodging.sh <release> <out dir> <ISO2> [ISO2 ...]}"
out="${2:?usage: export-lodging.sh <release> <out dir> <ISO2> [ISO2 ...]}"
shift 2
[ "$#" -gt 0 ] || { echo "name at least one country"; exit 1; }
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
for cc in "$@"; do
  docker run --rm -v "$here:/scripts:ro" -v "$out:/out" -w /out python:3.12-slim \
    sh -c "pip install --quiet --disable-pip-version-check duckdb && \
           python -I /scripts/export_lodging.py '$release' '$cc' '/out/$(echo "$cc" | tr 'A-Z' 'a-z')_lodging.csv' ${BBOX:-}"
done
