#!/bin/bash
# The image as the server will run it: with its compose file, behind its Traefik, on an empty database. Whether it starts
# with nothing but the documented settings, answers at both hosts and over gRPC, calls others over https, keeps its files,
# gets over a database that is away for a moment, and stops in time.
#
#   image.sh IMAGE      needs Docker, curl, grpcurl and openssl, and the database of the tests (../test-db/up.sh)
cd "$(dirname "$0")" || exit 1
export IMAGE=${1:?the image} DATABASE=abeds_image PARTNER_HOST=new.example COMPOSE_PROJECT_NAME=abeds-image APP_KEY VOUCHED
db=abeds-engine-db; networks=(udp-network dokploy-network); made=()
compose() { docker compose --project-directory . -f ../../docker-compose.yml -f real.yml "$@"; }
sql() { docker exec -i $db psql -U postgres -h 127.0.0.1 -XqAt -v ON_ERROR_STOP=1 "$@"; }
cleanup() {
    compose down --volumes --timeout 1 >/dev/null 2>&1
    docker network disconnect udp-network $db 2>/dev/null
    [ ${#made[@]} = 0 ] || docker network rm "${made[@]}" >/dev/null
    sql -c "DROP DATABASE IF EXISTS $DATABASE"
    rm -rf "$VOUCHED"
}
VOUCHED=$(mktemp -d)
trap cleanup EXIT
failed=0
expect() { if [[ $3 == $2 ]]; then echo "ok    $1 -> $3"; else echo "WRONG $1 -> '$3', expected $2"; failed=1; fi; }
ask() { curl -sk -m 10 --resolve "$1:18443:127.0.0.1" "https://$1:18443$2" "${@:3}"; }
status() { ask "$@" -o /dev/null -w '%{http_code}'; }
rpc() { grpcurl -insecure -max-time 10 -authority new.example 127.0.0.1:18443 "$@" 2>&1 | tr '\n' ' '; }

for network in "${networks[@]}"; do
    docker network inspect "$network" >/dev/null 2>&1 || { docker network create "$network" >/dev/null && made+=("$network"); }
done
docker network connect udp-network $db 2>/dev/null
sql -c "SET client_min_messages = warning" -c "DROP DATABASE IF EXISTS $DATABASE" -c "CREATE DATABASE $DATABASE"
sql -d $DATABASE <../../crates/db/database/schema/postgres-schema.sql >/dev/null || exit 1

# A certificate of an authority that is made up here, and the image's own list of authorities with that one in it.
certificate() { openssl "$@" 2>/dev/null; }
certificate req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Made up" -keyout "$VOUCHED/authority.key" -out "$VOUCHED/authority.pem"
certificate req -newkey rsa:2048 -nodes -subj /CN=rates.example -keyout "$VOUCHED/rates.key" -out "$VOUCHED/request.pem"
certificate x509 -req -in "$VOUCHED/request.pem" -CA "$VOUCHED/authority.pem" -CAkey "$VOUCHED/authority.key" -CAcreateserial \
    -days 2 -extfile <(echo subjectAltName=DNS:rates.example) -out "$VOUCHED/rates.pem"
docker run --rm --entrypoint cat "$IMAGE" /etc/ssl/certs/ca-certificates.crt >"$VOUCHED/own.crt"
cat "$VOUCHED/own.crt" "$VOUCHED/authority.pem" >"$VOUCHED/authorities.crt"
# Beside its certificate, because Docker may not be allowed to read the folder of the project, as on a Mac.
cp rates.py "$VOUCHED/"
chmod -R a+rX "$VOUCHED"
compose up --detach --quiet-pull rates 2>&1 | grep -i error

APP_KEY=$(docker run --rm "$IMAGE" key:generate --show)
expect "a key from the image" "base64:" "${APP_KEY:0:7}"
expect "migrating after the baseline" "No pending migrations found." "$(compose run --rm --no-deps -T abeds-engine migrate --force 2>&1 | tail -1)"
expect "the partner keys of the settings" "Copied: made-up" "$(compose run --rm --no-deps -T abeds-engine partner-keys:import 2>&1 | grep -o "Copied: .*")"
# A server that has only the image's own list asks nobody whose certificate is made up.
strict=$(AUTHORITIES=own.crt compose run --detach --no-deps abeds-engine serve 2>/dev/null)
refusal() { docker logs "$strict" 2>&1 | grep -m 1 refresh-exchange-rates; }
for _ in $(seq 40); do [ -n "$(refusal)" ] && break; sleep 0.5; done
expect "somebody whose certificate is made up" "a certificate error" "$(refusal | grep -qi certificate && echo a certificate error || refusal)"
docker rm -f "$strict" >/dev/null

compose up --detach --quiet-pull 2>&1 | grep -i error
box=$(compose ps --quiet abeds-engine)
health() { docker inspect "$box" --format '{{.State.Health.Status}}'; }
for _ in $(seq 60); do [ "$(health)" = healthy ] && break; sleep 1; done
expect "the health check of the image" healthy "$(health)"
expect "its user" 10001 "$(docker exec "$box" id -u)"
expect "how many files it may open" 524288 "$(docker exec "$box" sed -n 's/^Max open files *\([0-9]*\).*/\1/p' /proc/1/limits)"

rate() { sql -d $DATABASE -c "SELECT rate_per_usd::float8 FROM own_portal.fx_rates WHERE currency_code = 'SAR'"; }
for _ in $(seq 20); do [ "$(rate)" = 3.76 ] && break; sleep 0.5; done
expect "the exchange rates over https" 3.76 "$(rate)"

for _ in $(seq 40); do [ "$(status new.example /login)" = 200 ] && break; sleep 0.5; done
expect "the sign-in page of the portal" 200 "$(status new.example /login)"
expect "the page of the agencies" 200 "$(status agents.example /login)"
expect "a host that nobody knows" 404 "$(status other.example /login)"
expect "the portal without signing in" 401 "$(status new.example /portal/me)"
jar=$(mktemp); body='{"username":"made-up","password":"made-up-password"}'
expect "signing in" 200 "$(status new.example /portal/login -c "$jar" -H 'Content-Type: application/json' -H 'Origin: https://new.example' -d "$body")"
me() { ask new.example /portal/me -b "$jar" | cut -c1-160; }
expect "the portal after it" '*"made-up"*' "$(me)"
expect "a partner without a key" 401 "$(status new.example /client/v1/bookings/none)"
expect "what gRPC offers" '*abeds.v1.SearchService*' "$(rpc list)"
expect "gRPC without a key" '*Unauthenticated*' "$(rpc abeds.v1.SearchService/Search)"
# A refusal comes before the body was read. It must not end a connection that Traefik has for the next request.
long=$(mktemp); head -c 300000 /dev/zero >"$long"; key='Authorization: ABEDS apikey=nobody,signature=none,timestamp=1'
expect "40 long requests with a wrong key" 401 "$(for _ in $(seq 40); do
    status new.example /client/v1/search/by-location -H "$key" --data-binary @"$long" &
done | fold -w 3 | sort -u | tr '\n' ' ' | sed 's/ $//')"
rm "$long"
expect "the session log in its volume" '*catalog.sqlite*' "$(docker exec "$box" ls storage/session-log | tr '\n' ' ')"
echo "      memory after that: $(docker stats --no-stream --format '{{.MemUsage}}' "$box")"

# As when it starts again: every connection ends, and for a while there is no new one.
sql -c "ALTER DATABASE $DATABASE ALLOW_CONNECTIONS false" \
    -c "SELECT count(pg_terminate_backend(pid)) FROM pg_stat_activity WHERE datname = '$DATABASE'" >/dev/null
# Nobody can be recognized then, which is no reason to forget who is signed in.
expect "without the database" "503 200 401" "$(status new.example /health) $(status new.example /login) $(status new.example /portal/me -b "$jar")"
sleep 12
sql -c "ALTER DATABASE $DATABASE ALLOW_CONNECTIONS true"
expect "as soon as it is back" 200 "$(status new.example /health)"
expect "who was signed in still is" '*"made-up"*' "$(me)"
expect "the container was not started again" 0 "$(docker inspect "$box" --format '{{.RestartCount}}')"
rm "$jar"

began=$(date +%s); compose stop abeds-engine >/dev/null 2>&1; took=$(($(date +%s) - began))
expect "stopping" "0 in time" "$(docker inspect "$box" --format '{{.State.ExitCode}}') $([ $took -le 22 ] && echo in time || echo "after $took s")"
[ $failed = 0 ] || docker logs "$box" 2>&1 | tail -15
exit $failed
