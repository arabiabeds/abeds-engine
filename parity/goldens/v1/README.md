# API v1 goldens

What the Go service writes, recorded for the Rust tests. Every value is synthetic.

| File | Holds | Read by |
|---|---|---|
| `json_values.json` | Go's JSON text for strings, floats, times and free documents | `crates/foundation/tests/json.rs` |
| `answers/*.jsonl.gz` | Random values of every answer type: `[neutral input, Go's body]` | `crates/partner-api/tests/v1_answers.rs` |
| `http_answers.jsonl` | Handler answers of the Go router over fakes | `crates/partner-api/tests/v1_recorded.rs` |
| `http_behaviour.jsonl` | Paths, methods, bodies, compression and headers at the edges | the error bodies only, `v1_recorded.rs` |
| `partner_http.json.gz`, `act_as.json.gz` | The Go repository's own recordings of bookings and searches | `v1_recorded.rs` |
| `grpc_main_wire.json`, `grpc_messages.jsonl.gz` | Booking answers, and random messages of every `abeds.v1` type | `crates/partner-api/tests/v1_grpc.rs` |
| `request_bodies.jsonl.gz` | Request bodies with the value or the error Go's decoder gives | nothing yet: for the request decoder |

In the two `http_*` files the date, the session id, timings, webhook secrets and timestamps are
replaced, so a `Content-Length` can differ from the length of the body beside it. A request or a
body that is not UTF-8 is written in hex.

The recorders are the Go tests in `recorder/`. To record again, copy them into a copy of the Go
repository, each into `internal/<its package>`, and run `TestParity*`. They write into `V1_GOLDEN_DIR` and skip without it.
