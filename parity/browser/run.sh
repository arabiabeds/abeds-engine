#!/usr/bin/env bash
# run.sh <copy of the Go repository> [arguments of playwright]: the browser tests of the Go service against this one.
# See README.md.
set -euo pipefail
cd "$(dirname "$0")/../.."
suite=$(cd "$1/e2e" && pwd); shift
url=http://127.0.0.1:8124

work=$(mktemp -d)
cargo test --workspace --test serve --no-run
cargo test --workspace --test serve -- --ignored --nocapture >"$work/server.log" 2>&1 &
server=$!
# The server takes the made-up people out when it is asked to stop.
trap 'pkill -TERM -P $server; wait $server && rm -r "$work" || tail -n 20 "$work/server.log"' EXIT
until curl -sf -o /dev/null "$url/api/v1/health"; do
    kill -0 $server || exit 1
    sleep 0.5
done

password=made-up-password
export E2E_BASE_URL=$url
export E2E_PORTAL_USER=browser-viewer E2E_PORTAL_PASS=$password
export E2E_OPERATOR_USER=browser-operator E2E_OPERATOR_PASS=$password
export E2E_PLATFORM_OWNER_USER=browser-owner E2E_PLATFORM_OWNER_PASS=$password
cd "$suite"
[ -d node_modules ] || npm ci --no-audit --no-fund
npx playwright test --ignore-snapshots "$@"
