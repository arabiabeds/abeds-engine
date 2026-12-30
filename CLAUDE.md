# CLAUDE.md

@AGENTS.md

Communication language is Turkish; **everything in the repository is English.** [`README.md`](README.md) is the front door,
[`AGENTS.md`](AGENTS.md) says how code is written here, and this file holds the rules and traps that the code does not show.

**If you change a behaviour described here, change the line in the same commit.** A confidently wrong sentence in this file
costs more than a missing one. Which rules a test holds is in [`docs/ENFORCED-RULES.md`](docs/ENFORCED-RULES.md).

Keep this file short: it is read at the start of every session. Details belong into the README of the crate, history into git.

## Code map

Read [`docs/CODEMAP.md`](docs/CODEMAP.md) before searching the code. Keep it current in the same pull request when you add,
rename or move something it lists.

## The Go service is the reference

`booking-engine` is live, goes on changing, and works on the same database. This engine has to answer like it.

- **A difference from Go is a bug, unless it stands in
  [`docs/DIFFERENCES-FROM-GO.md`](docs/DIFFERENCES-FROM-GO.md).** Do not "repair" what is listed there. Add a line when you
  add a difference, with the reason.
- `parity/go-changes.sh ../booking-engine` says what has changed there since it was taken over. When you port a change,
  record its goldens again and then move `base` in `parity/go-sources.txt`.
- `resources/web/` and `resources/developer/` are copies. Only `parity/web.sh` changes them.
- That repository is read-only from here. So is `supplier-integrations-library`.

## Never the live database

- `DATABASE_URL` names a local database, always. Tests use the container of `parity/test-db` and nothing else.
- **Only the Go service changes the live schema** until it is retired. `migrate` does not run there, and the first run after
  that comes after `baseline:adopt`.
- `migrate:fresh` is refused by our own command: the framework's drops every table in the search path, and `public` holds
  the tables of other projects. Do not take the refusal out.
- No real row goes into a recording, a test or an output. Names and addresses in goldens are made up.

## Rules that cost money when broken

- **Money is written inside a transaction, and the function takes that transaction as an argument.** Outside of one the
  framework sends a statement again when the connection is lost, writes included. A payment would be there twice.
- **The order of locks is fixed:** client advisory lock, client row, agency rows by id, link rows. The Go service takes them
  in the same order, on the same rows.
- **The hold is the authority.** Price, currency, refundability, supplier and dates come from the hold, never from what the
  client sends again.
- **Every attempt is a row before the supplier is called**, and what follows a supplier's answer runs to its end when the
  client hangs up (`abeds_db::to_the_end`).
- **Nothing is cancelled automatically.** A create whose outcome nobody knows is looked up. When it stays unknown, it becomes
  a Case for our staff.
- **`ErrorKind::Ambiguous` means that the booking may exist.** Never treat it as a refusal.
- The ledger of an agency is only added to. A mistake is corrected with another row.
- Money is `f64`, rounded as in Go: half away from zero, in the same order of operations. A sum in another order can differ by
  a cent.
- Partner events are written in the transaction of the booking.

## A mapping finds the price, never the product

Hotels and rooms are merged only to find the best price. Everything a customer reads about the product (name, address,
photos, rooms, terms, taxes) is the content of the supplier whose offer won. A wrong mapping may cost a better price. It must
never show the wrong hotel.

- **A merge cannot be undone.** The only way back is to detach one member. A rejection by an operator is final.
- Scores are equal to Go's to the last bit, on amd64. No `mul_add` in `crates/matching`, and the order of a sum is part of the
  result.
- Suppliers get their own hotel codes and never a destination.
- A partner never learns who the supplier is: not the name, not its rate code, not its image address when the deployment
  names images by our own.

## Partner API v1 is frozen

- **Allowed:** a new endpoint, a new optional field, a new field in an answer, a new value of an open list, and a fix that makes
  the server do what the contract says.
- **Never:** removing or renaming, another type, unit or meaning, a stricter check, another status or error code, another
  default. That is a v2 beside v1.
- v1 stands **in front of the framework** (`src/http/middleware/partner_api.rs`), because the framework takes spaces away,
  makes `null` of an empty text and answers a failed validation in a form of its own. Do not move these routes into the
  framework's router.
- REST and gRPC share one implementation. An answer is worked out once, in the files beside `src/rest` and `src/grpc`.
- JSON matches Go's `encoding/json` byte for byte (`crates/foundation/src/json.rs`). Keep `float_roundtrip` on `serde_json`:
  without it a price can be read one bit off.

## Suppliers are not here

The integrations live in a library of their own, and probably in a service later. Write none in this repository: the engine
knows `crates/supplier` and nothing behind it. A rule that is special to one supplier belongs behind that interface too.

## Traps of the framework (0.5.0)

- Read the documents of the installed version first: `~/.cargo/registry/src/*/laravel-rust-0.5.0/docs`. PHP habits mislead.
- It pins a statement to a connection. Behind PgBouncer in transaction mode add `statement_cache_capacity=0` to the URL, or a
  part of the statements fails, and not in every short test.
- `search_path = own_portal, public` has to be set, or it finds the `migrations` table of another project.
- It takes no lock around `migrate`. Our table refuses a second record of the same name. A migration that runs outside of a
  transaction has to stand being run twice.
- Lists for `::text[]` are bound with `TextArray`.
- It closes a connection whose request body nobody has read, and Traefik then answers the next partner with `502`. Therefore
  `unread_bodies.rs`, and an idle time of 120 seconds, which is longer than Traefik's.
- It does not cancel the statement of a client that has gone. `client_connection_check_interval` ends it within three
  seconds.
- Its default memory allocator held the most memory in our measurements. The program uses jemalloc (`src/main.rs`).
- `make:migration` writes to `database/migrations`. Move the file to `crates/db/database/migrations`.
- `laravel::cache` keeps every value as JSON, in memory too. What a search shares is kept in `crates/search` instead.

## Signing in

- Four systems, and none accepts what another has issued: partner, portal, internal token, retail.
- **A change of a partner key counts from the row it has stored.** What it takes away ends at once on this server, also when
  the table cannot be read again. What it adds works only after the supplier rules were read behind it
  (`crates/auth/src/client/turn.rs`). Every write takes the turn first.
- The other service follows with its next reading: 10 seconds here, 30 in Go.
- `SUPPLIER_CREDENTIALS_KEY` seals the partner keys, the credentials of suppliers and the holds. With another key than the one
  they were sealed with, none of them opens.

## Work in the background

`src/app.rs` lists every tick at its top. Webhooks, the follow-up of bookings and the Cases of agencies may run **in one of the
two services only**, and are off here unless a setting switches them on. Two services doing it means two e-mails, two Cases or
two questions to a supplier.

Whatever is kept in memory has a limit and an owner. A new kind of thing to keep needs both, and a line in the memory table of
[`docs/DEPLOY.md`](docs/DEPLOY.md#memory).

## Tests

- One program at a time: `cargo test --workspace --test <file>`. All together take more than 10 GB of disk.
- No test reaches anything outside of this computer: suppliers, card providers, Mailgun, Salesforce, the AI gateway and webhook
  servers are made up or refused. `src/testing.rs` empties their keys, whatever `.env` has.
- Changes at the same moment and clients that hang up cannot be recorded. They are in the tests that end in `_alone.rs`.
- The clone `abeds_catalogue` is shared. Nothing else may use it while a comparison runs, and a run of all of them starts with
  `parity/goldens/catalogue/tidy.sh`.

## Before a pull request

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Then the tests of what you touched, and the comparisons of its crate. GitHub runs only what needs no copy of the data, so the
comparisons with Go are on whoever opens the pull request.
