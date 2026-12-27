#!/bin/bash
# The labels of docker-compose.yml and the rule in partners.yml, in the Traefik of the server: who gets which request
# while both services run. The services are stand-ins (stand-in.yml). Needs Docker and curl.
cd "$(dirname "$0")" || exit 1
export PARTNER_HOST=new.example COMPOSE_PROJECT_NAME=abeds-routing
compose() { docker compose --project-directory . -f ../../docker-compose.yml -f stand-in.yml "$@"; }
networks=(udp-network dokploy-network); made=()
cleanup() { compose down --volumes --timeout 1 >/dev/null 2>&1; [ ${#made[@]} = 0 ] || docker network rm "${made[@]}" >/dev/null; }
trap cleanup EXIT
for network in "${networks[@]}"; do
    docker network inspect "$network" >/dev/null 2>&1 || { docker network create "$network" >/dev/null && made+=("$network"); }
done
compose up --detach --quiet-pull 2>&1 | grep -i error
traefik=$(compose ps --quiet traefik)

ask() { curl -sk -m 5 --resolve "$1:18443:127.0.0.1" "https://$1:18443$2" "${@:3}"; }
key() { echo "Authorization: ABEDS apikey=$1,signature=00,timestamp=1"; }
failed=0
expect() { if [ "$2" = "$3" ]; then echo "ok    $1 -> $3"; else echo "WRONG $1 -> '$3', expected $2"; failed=1; fi; }
for _ in $(seq 60); do [ "$(ask engine.example /)" = "go 8080" ] && break; sleep 0.5; done

expect "before the rule, a partner" "go 8080" "$(ask engine.example /client/v1/search -H "$(key moved-key)")"
# Copied in, because on macOS the container may not read this folder.
docker cp --quiet partners.yml "$traefik:/dynamic/"
for _ in $(seq 40); do [ "$(ask engine.example /client/v1/search -H "$(key moved-key)")" = "here 8080" ] && break; sleep 0.25; done
expect "a moved partner, REST" "here 8080" "$(ask engine.example /client/v1/search -H "$(key moved-key)")"
expect "a moved partner, REST at the old address" "here 8080" "$(ask engine.example /api/v1/search -H "$(key moved-key)")"
expect "a moved partner, gRPC" "here 9090" "$(ask engine.example /abeds.v1.SearchService/Search -H "$(key moved-key)" -d '')"
expect "another partner, REST" "go 8080" "$(ask engine.example /client/v1/search -H "$(key other-key)")"
expect "another partner, gRPC" "go 9090" "$(ask engine.example /abeds.v1.SearchService/Search -H "$(key other-key)" -d '')"
expect "the portal and its own requests" "go 8080" "$(ask engine.example /api/v1/search -H 'Cookie: abeds_session=x')"
expect "the host of this service, pages" "here 8080" "$(ask new.example /login)"
expect "the host of this service, gRPC" "here 9090" "$(ask new.example /abeds.v1.SearchService/Search -d '')"
docker exec "$traefik" rm /dynamic/partners.yml
for _ in $(seq 40); do [ "$(ask engine.example /client/v1/search -H "$(key moved-key)")" = "go 8080" ] && break; sleep 0.25; done
expect "after taking the rule away" "go 8080" "$(ask engine.example /client/v1/search -H "$(key moved-key)")"
exit $failed
