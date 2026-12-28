# Matching goldens

What the Go matcher (`internal/matching`) decides, recorded for `crates/matching/tests/goldens`. Every
hotel and room is synthetic. Floats in the goldens are exact hex; in the inputs they are the shortest
decimal that reads back to the same bits.

| File | Holds |
|---|---|
| `score_golden.txt.gz`, `room_golden.txt.gz` | The Go repository's own goldens, unchanged |
| `score_inputs.json.gz`, `room_inputs.json.gz` | The pages they were made from |
| `score_stress_*` | A hotel page with hostile Unicode, codes, images, places, buildings and room lists |
| `room_stress_*` | A room page with room codes, rejected pairs, held classes and merges that absorb rooms |
| `export_inputs_test.go` | The Go test that writes everything but the two goldens in the first row |

To record again, copy `export_inputs_test.go` into `internal/matching` of the Go repository and run:

```sh
GOARCH=amd64 go test ./internal/matching -run TestExport -count=1 -v -args -export-dir OUT -export-extra LARGE
```

It must be amd64 (Rosetta or an emulated container will do): on arm64 Go fuses `x*y + z`, the last bits
move, and the test refuses to export. `OUT/tables.rs` is `crates/matching/src/text/tables.rs`, the
letters and digits of the Unicode version Go was built with.

`LARGE` gets a page of 20,000 hotel pairs and one of 37,543 rooms, too big for the repository:

```sh
MATCHING_EXTRA=LARGE cargo test -p abeds-matching --release --test goldens -- --ignored --nocapture
```
