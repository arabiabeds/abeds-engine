#!/bin/sh
# Export the Overture building footprints around our properties, for
# `evidence:import-buildings FILE`. `evidence:find-buildings` then finds the one
# that each property stands in.
#
#   scripts/overture/export-buildings.sh <release> <points.csv> <out.csv> [radius_m]
#
#   e.g. scripts/overture/export-buildings.sh 2026-12-16.0 data/sa_points.csv data/sa_buildings.csv
#
# points.csv: header + property_id,lat,lng, e.g. one country's properties:
#   psql "$DATABASE_URL" -c "\copy (SELECT property_id, latitude AS lat, longitude AS lng
#     FROM own_portal.properties WHERE country_code = 'SA' AND latitude IS NOT NULL
#     AND NOT (latitude = 0 AND longitude = 0)) TO 'sa_points.csv' CSV HEADER"
# Only buildings whose bounding box comes within radius_m (default 300) of a
# point are exported: the whole buildings theme is ~280 GB.
#
# The latest release is the last prefix of
#   curl -s "https://overturemaps-us-west-2.s3.us-west-2.amazonaws.com/?list-type=2&prefix=release/&delimiter=/"
# Open data, no account: DuckDB reads the public bucket anonymously in a
# throwaway python:3.12-slim container (pip install duckdb); nothing is
# installed on the host.
set -eu
usage="usage: export-buildings.sh <release> <points.csv> <out.csv> [radius_m]"
release="${1:?$usage}"
points="${2:?$usage}"
out="${3:?$usage}"
radius="${4:-300}"
here="$(cd "$(dirname "$0")" && pwd)"
pdir="$(cd "$(dirname "$points")" && pwd)"
mkdir -p "$(dirname "$out")"
odir="$(cd "$(dirname "$out")" && pwd)"
docker run --rm -v "$here:/scripts:ro" -v "$pdir:/in:ro" -v "$odir:/out" -w /out python:3.12-slim \
  sh -c "pip install --quiet --disable-pip-version-check duckdb && \
         python -I /scripts/export_buildings.py '$release' '/in/$(basename "$points")' '/out/$(basename "$out")' '$radius' && \
         chmod a+r '/out/$(basename "$out")'"
