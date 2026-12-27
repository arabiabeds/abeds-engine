# search-memory

What a search costs in memory and time, in the Go service and in `crates/search`, on the same
supplier answers.

Three sides are compared:

- **go**: the service's own code, unchanged. A portal search leaves its content, its raw offers, its
  built hotels and an offer registry entry per offer in memory.
- **go lean**: Go with the layout of `crates/search` (`go/leanpool.go`): every offer kept once, hotels
  built again for the page that shows them. It separates what the design saves from what Rust saves.
- **rust**: `crates/search`.

## Running it

1. Copy `go/membench.go` and `go/leanpool.go` into `internal/search`, and `go/cmd/main.go` into
   `cmd/membench`, of a **scratch copy** of the Go repository, never the working one. Build it.
2. `membench generate DIR HOTELS` writes the input: two suppliers, 40 offers per hotel, with taxes,
   remarks, bed options and cancellation windows.
3. `output` writes the whole answer of either side (`LEAN=1` for go lean); `compare.py` lists every
   difference by value. It does not check the bytes: Go writes `300` where Rust writes `300.0`.
4. `measure.py` measures on macOS, `linux.sh` in a Linux container. Run nothing else meanwhile.

`held N` keeps N portal searches, `registered N` N partner searches, `load W S` runs whole searches on
W threads for S seconds.

## Result, 2026-12-24

The day before there were 0 differences between the three sides over 1,000 hotels and 40,000 rates. Peak
resident memory in MB in a Linux container (arm64, 8 CPUs), searches of 300 hotels and 12,000 offers, one run of each and two of the
last row:

| | go | go lean | go lean, `GOGC=50` | rust, jemalloc | rust, system | rust, mimalloc |
| --- | --- | --- | --- | --- | --- | --- |
| 4 portal searches held | 205 | 116 | 97 | 77 | 68 | 146 |
| 16 portal searches held | 815 | 315 | 277 | 245 | 235 | 427 |
| 16 partner searches held | 362 | 326 | 267 | 215 | 196 | 392 |
| 8 searches running at once | 500, 546 | 453, 384 | 236, 256 | 450, 444 | 184, 184 | 429, 466 |

A day earlier, over five to seven runs, 8 searches at once took 519 to 638 MB in Go, 271 to 310 with
jemalloc, 175 with the system's allocator and 424 to 453 with mimalloc. Go did 22 searches per second,
Rust 100 with jemalloc, 73 with the system's allocator and 93 with mimalloc. Over HTTP and with the
database the allocators differ by at most 5 % in speed: see [`search-time`](../search-time/).

- The layout saves most of the held memory, Rust saves more on top and does about four times the
  searches per second.
- 600 bytes of every offer are the supplier's sealed state, the same on every side: about 7 of the
  14 MB that a further portal search takes here. Only a store outside the process takes them away.
- The allocator matters as much as the code under load. mimalloc, which the framework comes with, is the
  worst of the three here, and the system's is the best. Over five days of changing load that is
  different, and the application has jemalloc: see [`search-time`](../search-time/).

Not measured: real traffic, a service running for days (fragmentation), the services at rest. The
supplier answers are generated; the size of the sealed state is the one the Go registry's own
benchmark uses. There is no database or supplier wait in a search here.
