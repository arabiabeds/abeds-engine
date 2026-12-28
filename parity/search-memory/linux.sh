#!/bin/bash
# Peak memory of both sides in a Linux container. Run nothing else meanwhile.
# Usage: linux.sh GO_LINUX_BINARY DATA_DIR
set -euo pipefail
if [ "${1:-}" != inside ]; then
  root=$(cd "$(dirname "$0")/../.." && pwd)
  # A copy, because Docker may not be allowed to read the folder the repository is in.
  copy=$(mktemp -d)
  trap 'rm -rf "$copy"' EXIT
  mkdir "$copy/repo"
  cp -R "$root"/{Cargo.toml,Cargo.lock,src,crates,parity} "$copy/repo/"
  cp "$1" "$copy/go-side"
  cp -R "$2" "$copy/data"
  docker run --rm -v "$copy:/w:ro" rust:1-slim bash /w/repo/parity/search-memory/linux.sh inside
  exit
fi

cd /w/repo
command -v make >/dev/null || { apt-get update && apt-get install -y make; } >/dev/null 2>&1 # for jemalloc
builds=()
for allocator in mimalloc jemalloc system; do
  cargo build --quiet --locked --release -p search-memory --no-default-features --features "$allocator" \
    --target-dir "/tmp/$allocator" & builds+=($!)
done
for build in "${builds[@]}"; do wait "$build"; done

peak() { # the highest resident memory the kernel saw, in MB
  "$@" >/dev/null & local pid=$! peak=0 now
  while now=$(awk '/VmHWM/{print $2}' "/proc/$pid/status" 2>/dev/null) && [ -n "$now" ]; do peak=$now; sleep 0.02; done
  wait "$pid"
  printf ' %6d' $((peak / 1000))
}
measure() { # LABEL COMMAND...: every run once, the load twice because it varies more
  printf '  %-18s' "$1"; shift
  for run in "held /w/data 4" "held /w/data 16" "registered /w/data 16" "load /w/data 8 2" "load /w/data 8 2"; do peak "$@" $run; done
  echo
}
printf '\n  %-18s  held4 held16  reg16  load8  load8\n' 'peak MB'
measure go /w/go-side
measure 'go lean' env LEAN=1 /w/go-side
measure 'go lean, GOGC=50' env LEAN=1 GOGC=50 /w/go-side
for allocator in mimalloc jemalloc system; do measure "rust, $allocator" "/tmp/$allocator/release/search-memory"; done
