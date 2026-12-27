#!/bin/bash
# Experiment 1. Needs a scratch PostgreSQL in DATABASE_URL, plus curl and grpcurl.
cd "$(dirname "$0")/../.."
BIN=$PWD/target/debug/listeners; OUT=$(mktemp -d); WEB=18100 GRPC=18102
export APP_ENV=production APP_DEBUG=false APP_BASE_PATH=$OUT GRPC_ADDRESS=127.0.0.1:$GRPC SERVER_PORT=$WEB
start() { "$BIN" serve --port $WEB >"$OUT/log" 2>&1 & PID=$!; for _ in $(seq 50); do curl -sf localhost:$WEB/up >/dev/null && return; sleep 0.1; done; echo "did not start"; cat "$OUT/log"; exit 1; }
web() { curl -s -m 20 -w ' [%{http_code} after %{time_total}s]' localhost:$WEB$1; echo; }
rest() { curl -sN -m 20 -w ' [%{http_code} after %{time_total}s]' "localhost:$WEB$1" "${@:2}" | tr '\n' ' '; echo; }
rpc() { grpcurl -plaintext -max-time 20 "${@:2}" localhost:$GRPC "$1" 2>&1 | tr -d ' \n'; echo; }
refused() { for port in $WEB $GRPC; do nc -z 127.0.0.1 $port 2>/dev/null && echo "  $port still accepts" || echo "  $port refuses"; done; }
search=abeds.v1.SearchService
now() { python3 -c 'import time; print(time.time())'; }
took() { python3 -c "import sys,time; print(f'{time.time()-float(sys.argv[1]):.1f} s')" "$1"; }

echo "== two servers, one process"; start
echo "listening: $(lsof -nP -a -p $PID -iTCP -sTCP:LISTEN 2>/dev/null | awk 'NR>1{print $9}' | sort -u | tr '\n' ' ')"
echo "laravel db: $(web /api/db)"; echo "rest health: $(rest /v1/health)"; echo "rest db: $(rest /v1/db)"
echo "grpc health: $(rpc grpc.health.v1.Health/Check -d "{\"service\":\"$search\"}")"
echo "grpc services: $(grpcurl -plaintext localhost:$GRPC list | tr '\n' ' ')"
echo "grpc db: $(rpc $search/Search -d '{}')"
echo "body untouched: $(rest /v1/echo -H 'content-type: application/json' --data-binary '{"a": "  x  ",  "b":1.0}')"
echo "sse: $(rest /v1/events/2)"; echo "grpc stream: $(rpc $search/SearchStream -d '{"occupancy":2}')"
echo "rest panic: $(rest /v1/panic)"; echo "grpc panic: $(rpc $search/Search -d '{"destination":"panic"}')"; echo "after the panics: $(rest /v1/health)"

work() {
    (echo "laravel: $(web /api/slow/$1)") & (echo "rest: $(rest /v1/slow/$1)") & (echo "sse: $(rest /v1/events/$2)") &
    (echo "grpc stream: $(rpc $search/SearchStream -d "{\"occupancy\":$2}")") &
}
echo "== SIGTERM with four requests in progress"; work 3000 12; sleep 1; began=$(now); kill -TERM $PID; sleep 0.4; refused
wait $PID; echo "exit code $? after $(took $began)"; wait
echo "== SIGTERM with work whose client is gone"; start; curl -s -m 0.5 localhost:$WEB/api/left/3000; began=$(now); kill -TERM $PID
wait $PID; echo "exit code $? after $(took $began), $(grep -c 'finished without its client' "$OUT/log") of 1 finished"
echo "== SIGTERM, work longer than the 2 s grace time"; export SERVER_SHUTDOWN_TIMEOUT=2; start; work 9000 36; sleep 1; began=$(now); kill -TERM $PID
wait $PID; echo "exit code $? after $(took $began)"; wait; unset SERVER_SHUTDOWN_TIMEOUT
echo "== the gRPC port is taken"; nc -l 127.0.0.1 $GRPC >/dev/null & nc=$!; sleep 0.3; "$BIN" serve --port $WEB 2>&1 | tail -2; echo "exit code ${PIPESTATUS[0]}"
echo "== another command while the port is taken"; "$BIN" route:list 2>&1 | head -4; kill $nc 2>/dev/null
rm -r "$OUT"
