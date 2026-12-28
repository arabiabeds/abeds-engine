# db

The only place with SQL against `own_portal`.

- Runs on the framework's database layer. Statements are carried over from the Go service as SQL,
  not rewritten as models.
- **A function that writes money takes the transaction as an argument.** Outside a transaction the
  framework repeats a statement after a lost connection, writes included; the Go driver never does.
- Lock order is part of the interface: client advisory lock → client row → agency rows by id →
  link rows.
- Schema changes are framework migrations in `database/migrations`, on top of one baseline schema.
  Until the Go service is retired, only the Go service changes the production schema.

## What the content pages read

`properties::page` and `properties::detail` read what one supplier says about its property, `rooms::of_property`
its rooms. `regions` lists places with an operator's corrections, `suggestions` completes what somebody
types, `stats` counts. `crates/partner-api/tests/content.rs` compares them with the Go service.

## What a search reads

`destinations` finds the place, `hotels` the hotels in it and the supplier properties behind them,
`properties` and `rooms` their content. `fx_rates`, `suppliers` and `supplier_access` are read once and
kept by the caller. The only write is `outline_parts`: the first search of a destination cuts its
outline into pieces and stores them.

`tests/catalogue.rs` compares all of it with the Go service on a clone of real hotel data: make the
clone first, see `parity/goldens/catalogue`.

## Baseline

`database/schema/postgres-schema.sql` is the result of the Go service's 110 migration files, seed
rows included. `baseline.sh` writes it again from a database that has them; use the `pg_dump` of the
production major version, a newer one writes settings the older server refuses.

The command `baseline:adopt` marks a database the Go service built as being at the baseline, without running
it. It refuses when the Go ledger differs from the one in `database/schema/go-ledger.sha256`. Run it
before the first `migrate`: without it the framework tries to load the schema into the live database.

## Connecting

- `jit = off`, as in the Go service. With `jit` on, PostgreSQL compiles the large selections anew every time:
  cutting and selecting Türkiye takes 1.6 s instead of 0.4 s.
- `statement_timeout` is 15 seconds in the server, as in the Go service, or `DB_STATEMENT_TIMEOUT_MS`. A command has an
  hour.
- `search_path = own_portal, public`, or the framework finds another project's `public.migrations`.
- `client_connection_check_interval = 1s`: when a client gives up, the framework closes the connection two seconds later,
  and PostgreSQL ends the statement as soon as it notices. The Go service cancels it at once.
- Behind PgBouncer in transaction mode: add `statement_cache_capacity=0` to the URL, and set
  `search_path`, `statement_timeout`, `client_connection_check_interval` and `jit` on the database role. PgBouncer
  refuses them as connection parameters, or drops them silently when told to ignore them.
- `migrate:fresh` is refused (`src/console/database.rs`). The framework's command drops everything in the schemas of the
  search path, and `public` holds tables of other projects. The role that serves requests must not own the tables either.
