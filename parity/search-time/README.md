# search-time

How long a partner's search takes, and what the process holds meanwhile, in the Go service and here: the
real REST routes, sign-in, session log and database reads on the clone of `parity/goldens/catalogue`, with
the made-up suppliers of `parity/goldens/search` behind them. Both services have 25 database connections
and keep the offers of 15 minutes, up to 200,000.

`parity/search-memory` measures the same engine without HTTP and database, on generated supplier answers.

## Running it

1. In a **scratch copy** of the Go repository that has the recorders of `parity/goldens/search`, copy
   `go/parity_serve_test.go` into `internal/server` and build it with `go test -c ./internal/server`.
2. Start that binary with `-test.run TestParityServe -test.timeout 0`, `SERVE_ADDRESS=127.0.0.1:18201`,
   `CATALOGUE_DSN` naming the clone and, as it seals every offer, `SUPPLIER_CREDENTIALS_KEY` with 32 made-up
   bytes in base64. Or start `cargo run --release -p search-time`, which listens on 18202.
3. `load.py PORT WORKERS SECONDS` sends the recorded searches and prints time, memory and CPU.

Measure one server at a time and run nothing else meanwhile. For another allocator build with
`--no-default-features --features system` (or `mimalloc`).

## The long run

A server that runs for weeks can break its memory into pieces and grow, which no measurement of a minute shows. This one
runs the three allocators side by side in Linux, for as many hours as it is told, and every seven minutes go like a small
day: busy, a peak, calm, silent:

```bash
docker build -f parity/search-time/Dockerfile -t search-time .    # from the root of the project
parity/search-time/long.py HOURS
```

It asks every server for all recorded searches first, and stops at the first search that fails: a server that refuses
does no work and holds little, which looks like a good result. Each server opens up to 25 connections, so the database
has to let in more than the usual 100: `parity/test-db/up.sh` allows 300.

The Go service runs beside them under the same load when `GO_SERVER` names its test program for Linux. In the scratch copy
of step 1 above, on a computer with an Arm processor:

```bash
CGO_ENABLED=0 GOOS=linux GOARCH=arm64 go test -c -o go-server ./internal/server
```

### Its result, 2026-12-27

Five of those days, 46,650 searches for each server, all answered. "2 regions" is the system's allocator with
`MALLOC_ARENA_MAX=2`. What the container held at the end of the peak and of the silence, in MB:

| | jemalloc | system | system, 2 regions | mimalloc |
| --- | --- | --- | --- | --- |
| Day 1: peak / silent | 157 / 148 | 205 / 205 | 142 / 144 | 237 / 242 |
| Day 3: peak / silent | 165 / 146 | 215 / 215 | 155 / 155 | 255 / 240 |
| Day 5: peak / silent | 163 / 153 | 222 / 222 | 169 / 169 | 272 / 257 |
| Busy: median / 99 %, ms | 9 / 147 | 10 / 175 | 10 / 163 | 9 / 172 |

jemalloc is the only one that stays where it is and gives back what a peak took. The others grow with every day, the one
with two regions the fastest, by 6 to 8 MB. So the application has jemalloc, which costs no time.

The Go service and jemalloc, side by side on the same day, two of those days with 18,445 searches for each, all answered:

| | go | rust, jemalloc |
| --- | --- | --- |
| At the end of the peaks, MB | 371 and 374 | 182 and 166 |
| The highest of any minute, MB | 423 | 182 |
| Silent, MB | 369 and 362 | 155 and 144 |
| Busy: median / 99 %, ms | 12 / 169 | 9 / 65 |
| Peak: median / 99 %, ms | 14 / 197 | 10 / 81 |

Neither grows. These are searches of partners only: the portal's, of which Go holds a copy for each user, are measured in
`parity/search-memory`. The made-up suppliers must forget what they have answered, or the server that they run in seems to
grow without end: `ParityNameless` in the Go test sees to that.

## Result, 2026-12-24

On an Apple laptop, PostgreSQL in a container on the same machine. First 60 s with 8 searches at once,
then the two rows:

| | go | rust, mimalloc | rust, jemalloc | rust, system |
| --- | --- | --- | --- | --- |
| 8 at once: searches per second | 136 | 299 | 301 | 287 |
| 8 at once: median / 95 % / 99 %, ms | 41 / 178 / 254 | 20 / 70 / 91 | 20 / 69 / 89 | 21 / 72 / 95 |
| 24 at once: searches per second | 140 | 277 | 291 | 280 |
| 24 at once: median / 95 % / 99 %, ms | 143 / 433 / 597 | 79 / 176 / 262 | 77 / 170 / 232 | 78 / 177 / 264 |
| CPU time of a search, ms | 26 | 8 | 7 | 8 |
| Resident memory after 8 at once, MB | 460 | 301 | 229 | 194 |
| Resident memory after 24 at once, MB | 610 | 286 | 230 | 207 |

One at a time, in an earlier run: the median is 9 ms in Go and 5 ms here, the 95th percentile 88 and 32.

- Every answer had status 200. That the answers are the same is what `parity/goldens/search` checks.
- The offers have no sealed supplier state here. With one of 600 bytes a full registry holds about
  120 MB more, on either side.
- The memory is what macOS reports. The long run below tells what a Linux container holds.
- A real supplier takes seconds. What a customer waits for hardly changes; what a server can carry does.
