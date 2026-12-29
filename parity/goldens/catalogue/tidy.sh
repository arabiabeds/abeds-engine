#!/bin/bash
# Takes the dead rows out of the clone. The tests leave some at every run, and nothing else removes them because the
# clone has no autovacuum. With enough of them PostgreSQL takes a table for a larger one and reads it in another way, and
# a search for a word that thousands of hotels have in their name ("suites") then finds other hotels than the recording.
# The rows stay where they are, and so do the statistics.
#
#   ./tidy.sh          some seconds; before a round of all tests, and before recording
set -euo pipefail
docker exec abeds-engine-db psql -U postgres -h 127.0.0.1 -d abeds_catalogue -Xqt -v ON_ERROR_STOP=1 -c VACUUM
