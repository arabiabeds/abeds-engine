# decode goldens

What Go's `encoding/json` reads of well-formed and damaged documents: a field missing, `null`, of
another type or in another case. `crates/foundation/tests/decode.rs` reads the same ones.

The recorder needs nothing but Go. To record again, copy `recorder/` into an empty folder and run:

    go mod init decode && DECODE_GOLDEN_DIR=<this folder> go test ./... -count=1
