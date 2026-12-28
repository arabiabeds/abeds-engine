#!/bin/sh
# Look the ids of a supplier's list up in the catalogue of the whole company, and
# write what is there into the file that the `codes` step of `match:hotel-list`
# reads.
#
#   scripts/hotel-list/export-code-hits.sh <work dir> <output csv> [env file]
#
#   e.g. scripts/hotel-list/export-code-hits.sh work/jolly-tur data/jolly-tur/code_hits.csv
#
# Run it after `match:hotel-list <settings> --stage normalize`: that step makes
# 162015 of the id "162015.0", and ids are compared letter by letter. Then run
# the steps again from `codes` on.
#
# The database can only be reached inside the Docker network udp-network, so
# psql runs in a container there. DATABASE_URL comes from the env file (.env
# unless you name another one). The session is read-only.
set -eu
usage="usage: export-code-hits.sh <work dir> <output csv> [env file]"
work="${1:?$usage}"
out="${2:?$usage}"
envfile="${3:-.env}"
here="$(cd "$(dirname "$0")" && pwd)"
[ -f "$work/00_normalized.json" ] || { echo "run the normalize step first: there is no $work/00_normalized.json"; exit 1; }
[ -f "$envfile" ] || { echo "there is no $envfile with a DATABASE_URL"; exit 1; }
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
jq -r '.[].external_id' "$work/00_normalized.json" > "$tmp/codes.txt"
docker run --rm --network udp-network --env-file "$envfile" \
  -v "$here:/sql:ro" -v "$tmp:/work" -w /work postgres:16-alpine \
  sh -c 'PGOPTIONS="-c default_transaction_read_only=on" psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -X -f /sql/lookup_supplier_codes.sql'
mkdir -p "$(dirname "$out")"
cp "$tmp/code_hits.csv" "$out"
wc -l "$out"
