#!/bin/bash
# Experiment 6: the Go service's credit functions and ours spend the same limits at once.
#
#   SERVER=postgres://user:password@host:port WORKER=/path/to/credit-worker ./run.sh [seconds]
#
# SERVER must be a scratch PostgreSQL with a `go_schema` database that has every Go migration.
# WORKER is worker.go, built inside a copy of the Go repository as cmd/credit-worker.
cd "$(dirname "$0")" || exit 1
: "${SERVER:?}" "${WORKER:?}"
BIN=$PWD/../../../target/debug/phase0; OUT=$(mktemp -d); SECONDS_=${1:-15}; failed=0
trap 'rm -rf "$OUT"' EXIT
sql() { psql "$SERVER/$1?sslmode=disable" -XAtq "${@:2}"; }

load() { # database, rust search_path, extra worker flags
    sql postgres -c "drop database if exists $1" 2>/dev/null; sql postgres -c "create database $1 template go_schema"
    sql "$1" < fixture.sql
    sql "$1" -c "call public.pay($((SECONDS_ - 1)))" & sql "$1" -c "call public.watch($((SECONDS_ + 1)))" &
    "$WORKER" -dsn "$SERVER/$1?sslmode=disable" -seconds "$SECONDS_" "${@:3}" > "$OUT/$1.go" 2>&1 &
    env -i PATH="$PATH" APP_BASE_PATH="$OUT" APP_ENV=production DB_CONNECTION=postgres \
        DATABASE_URL="$SERVER/$1?sslmode=disable&options=-c%20search_path%3D${2//,/%2C}" \
        "$BIN" credit:load --seconds "$SECONDS_" > "$OUT/$1.rust" 2>&1 &
    wait
}
report() {
    echo "== $1"; echo "go   $(cat "$OUT/$1.go")"; echo "rust $(tail -2 "$OUT/$1.rust")"
    sql "$1" -c "select who||': lowest '||min(available)||', seen at zero '||count(*) filter (where available = 0)||' times, below zero '||count(*) filter (where available < 0) from public.seen group by who order by who"
}
expect() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "WRONG $1: $3, expected $2"; failed=1; fi; }
overspent() { sql "$1" -c "select count(*) > 0 from public.seen where available < 0"; }
deadlocks() { sql "$1" -c "select deadlocks from pg_stat_database where datname = current_database()"; }

plain=own_portal,public
load credit_main $plain & load credit_relink $plain -relink & load credit_nolock nolock,pg_catalog,$plain & wait
report credit_main; report credit_nolock
expect "both processes: no limit was ever exceeded" f "$(overspent credit_main)"
expect "both processes: no deadlock" 0 "$(deadlocks credit_main)"
expect "while the shared-limit link moves: no deadlock" 0 "$(deadlocks credit_relink)"
expect "control without our lock: the check does see overspending" t "$(overspent credit_nolock)"
exit $failed
