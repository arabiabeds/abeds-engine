# Session log goldens

Read by `crates/sessionlog/tests/goldens.rs`. Every value is synthetic; the bodies are encrypted with
a test key.

| File | Holds |
|---|---|
| `redaction.json.gz` | Bodies, URLs and headers, with what Go leaves of them |
| `writer.json.gz` | One scenario of four requests, as Go's log holds it |
| `store.json.gz` | A whole log directory Go wrote, one day already archived, and Go's answers about it |

To record again, copy `recorder/` into `internal/sessionlog/sqlitestore` of a copy of the Go
repository and run, there:

    SESSIONLOG_GOLDEN_DIR=… go test ./internal/sessionlog/sqlitestore -run TestParityRecord

To let Go read what Rust wrote, give both the same empty directory:

    SESSIONLOG_RUST_DIR=… cargo test -p abeds-sessionlog --test goldens
    SESSIONLOG_RUST_DIR=… SESSIONLOG_GOLDEN_DIR=… go test ./internal/sessionlog/sqlitestore -run TestParityReadsRust
