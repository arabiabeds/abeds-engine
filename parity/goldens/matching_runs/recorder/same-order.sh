#!/bin/bash
# Of several counterparts that are equally near and equally named, Go takes the ones that the database happens to find first.
# Ours takes the lowest ids, so the copy of the Go repository is made to do that too.
set -euo pipefail
file="$1/internal/db/matching_candidates.go"
last="			                ELSE 0 END DESC"
if ! grep -q "h.hotel_id, p.property_id$" "$file"; then
    [ "$(grep -c "^$last$" "$file")" = 1 ]
    python3 - "$file" "$last" <<'P'
import sys
path, last = sys.argv[1:]
text = open(path).read()
open(path, "w").write(text.replace(last + "\n", last + ",\n\t\t\t         h.hotel_id, p.property_id\n"))
P
fi
# One room of ours can have two names of a supplier, and then one pair of rooms can be found twice with one score. Go keeps
# either, ours the first one by name.
sed -i '' 's/sort\.Slice(scored, /sort.SliceStable(scored, /' "$1/internal/matching/room_intra.go"
