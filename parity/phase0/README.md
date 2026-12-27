# phase0

The database experiments of phase 0. **Scratch databases only:** they create, fill and drop
databases, and the PostgreSQL user must be allowed to.

Settings: `DB_CONNECTION=postgres` and a `DATABASE_URL` whose `search_path` is `own_portal, public`.

| Command | Shows |
| --- | --- |
| `phase0 migrate` on an empty database | the baseline schema and its seed rows |
| `baseline:adopt` of the application, then `phase0 migrate` | a database the Go service built is recorded and left as it is |
| `phase0 pooler:check` | session settings, the statement timeout and transaction locks on this connection; needs a table `pooler_counter (n int)` with one row |
| `phase0 pooler:lost-reply --listen A --upstream B` | a write whose reply is lost, outside and inside a transaction; `DATABASE_URL` points at A, the server is B, and a table `pooler_writes (note text)` exists |
| `credit/run.sh` | the Go and the Rust credit functions spending the same limits at once, with a run without our lock as the control |

`migrate` needs `psql` in `PATH` to load the baseline.
