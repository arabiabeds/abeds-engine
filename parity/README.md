# parity

Proof that the new engine answers like the Go one. Everything here is language-neutral.

- `go-changes.sh`: what changed in the Go service since each part here was written from it
  (`go-sources.txt`). Run it when a phase starts and ends, and before a customer moves.
- `test-db/`: the database of the tests (`up.sh`) and our own copy of the local development data in it
  (`copy.sh`). Never the live database. Its `bin/psql` runs the container's `psql` and reaches nothing else.
- `search-memory/`: memory per held search, Go beside Rust.
- `search-time/`: time, CPU and memory of whole searches over HTTP, Go beside Rust.
- `listeners/`: Laravel, REST and gRPC in one process as the application has them, and how it stops (`run.sh`).
- `routing/`: Traefik splitting partners between two services by API key (`run.sh`), the same with the real compose file
  and the rule for the server (`labels.sh`, `partners.yml`), the real image behind it (`image.sh`), and whether anything
  that strangers send stays in its memory (`strangers.py`).
- `browser/`: the browser tests of the Go service against this one, and a server with made-up suppliers to look for
  yourself (`run.sh`).
- `phase0/`: the database experiments: baseline, shared credit locks, PgBouncer. See its README.
- `goldens/`: the Go service's recorded answers and scores (wire, Postman, act-as, JSON
  reading, search requests, merged searches, partner answers, catalogue reads, match scores, sealed states, sign-in,
  session log), and the list of its addresses.

Recorded supplier exchanges contain customer data. They are never committed.

## Running the tests

Most tests need nothing, or an empty database, which they make themselves (`abeds_test_1`, …). These are the ones GitHub
runs too:

    parity/test-db/up.sh
    export PATH=$PWD/parity/test-db/bin:$PATH
    cargo test --workspace --lib $(parity/test-db/tests.sh without)

The others compare with the Go service on real hotel content. That is a clone of our copy, made once (1.4 GB), and it stays
on this computer. They all use the same one, so nothing else may use it meanwhile:

    parity/test-db/copy.sh
    parity/goldens/catalogue/clone.sh
    cargo test --workspace $(parity/test-db/tests.sh with)

All programs together take more than 10 GB. With less room, name one test at a time: `cargo test --workspace --test pages`.
