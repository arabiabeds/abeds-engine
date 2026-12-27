#!/bin/bash
# Experiment 8: split partners between two backends by their API key. Two copies of the listeners
# harness stand in for the services. Needs Docker, DATABASE_URL, curl and grpcurl.
cd "$(dirname "$0")" || exit 1
BIN=$PWD/../../target/debug/listeners; OUT=$(mktemp -d); PIDS=()
cleanup() { kill "${PIDS[@]}" 2>/dev/null; docker rm -f abeds-exp-traefik >/dev/null 2>&1; rm -rf "$OUT"; }
trap cleanup EXIT
copy() { BACKEND=$1 APP_ENV=production APP_DEBUG=false APP_BASE_PATH=$OUT GRPC_ADDRESS=127.0.0.1:$3 "$BIN" serve --port $2 >"$OUT/$1" 2>&1 & PIDS+=($!); }
copy go 18201 18202; copy rust 18301 18302
# The files are copied in: on macOS the container may not read this folder.
docker create --name abeds-exp-traefik --add-host host.docker.internal:host-gateway -p 127.0.0.1:18443:443 traefik:v3.6 \
    --entrypoints.websecure.address=:443 --providers.file.directory=/dynamic --providers.file.watch=true --log.level=ERROR >/dev/null
docker cp -q dynamic abeds-exp-traefik:/dynamic && docker cp -q rust.yml abeds-exp-traefik:/dynamic/rust.yml && docker start abeds-exp-traefik >/dev/null
auth() { echo "Authorization: ABEDS apikey=$1,signature=00,timestamp=1"; }
rest() { curl -sk -m 20 --resolve partner.test:18443:127.0.0.1 "https://partner.test:18443$1" "${@:2}"; }
rpc() { grpcurl -insecure -authority partner.test -servername partner.test "${@:3}" -import-path ../../proto -proto abeds/v1/search.proto -d "$2" 127.0.0.1:18443 "abeds.v1.SearchService/$1" 2>&1; }
for _ in $(seq 40); do [ "$(rest /v1/who)" = go ] && break; sleep 0.25; done
[ "$(rest /v1/who)" = go ] || { echo "not up"; docker logs abeds-exp-traefik 2>&1 | grep ERR; tail -3 "$OUT"/go "$OUT"/rust; exit 1; }
failed=0
expect() { if [ "$2" = "$3" ]; then echo "ok    $1 -> $3"; else echo "WRONG $1 -> '$3', expected $2"; failed=1; fi; }
status() { sed -n 's/.*"status": "\(.*\)".*/\1/p'; }

expect "REST, moved key" rust "$(rest /v1/who -H "$(auth moved-key)")"
expect "REST, other key" go "$(rest /v1/who -H "$(auth other-key)")"
expect "REST, no key" go "$(rest /v1/who)"
expect "REST, longer key with the same start" go "$(rest /v1/who -H "$(auth moved-key-2)")"
expect "REST, longer key with the same end" go "$(rest /v1/who -H "$(auth x-moved-key)")"
expect "REST, key in other case" go "$(rest /v1/who -H "$(auth MOVED-KEY)")"
expect "REST, fields in another order and spaced" rust "$(rest /v1/who -H 'authorization: abeds timestamp=1, signature=00 , ApiKey = moved-key')"
expect "REST, key only inside another field" go "$(rest /v1/who -H 'Authorization: ABEDS apikey=other,signature=apikey=moved-key')"
expect "gRPC, moved key" rust "$(rpc Search '{}' -H "$(auth moved-key)" | status)"
expect "gRPC, other key" go "$(rpc Search '{}' -H "$(auth other-key)" | status)"
expect "gRPC, no key" go "$(rpc Search '{}' | status)"
arrivals() { python3 -Iuc 'import sys,time
s=time.time(); a=[time.time()-s for l in sys.stdin if sys.argv[1] in l]
print("%d events over %.1f s" % (len(a), a[-1]-a[0]) if a else "no events")' "$1"; }
echo "SSE through the proxy:         $(rest /v1/events/8 -N -H "$(auth moved-key)" | arrivals data:)"
echo "gRPC stream through the proxy: $(rpc SearchStream '{"occupancy":8}' -H "$(auth moved-key)" | arrivals revision)"

for i in $(seq 200); do rest /v1/who -H "$(auth moved-key)" -w ' %{http_code}\n' >> "$OUT/during"; [ $i = 60 ] && docker exec abeds-exp-traefik rm /dynamic/rust.yml; done
echo "switching the partner back while it sends requests: $(sort "$OUT/during" | uniq -c | tr -s ' \n' ' ')"
expect "after switching back" go "$(rest /v1/who -H "$(auth moved-key)")"
exit $failed
