# abeds-engine: the ArabiaBeds booking engine on Laravel for Rust

One Rust program that does five jobs:

1. **Searches, quotes and books hotels** at several suppliers at once, and looks after what comes later: changes,
   cancellations, refunds, and bookings whose answer never came.
2. **Serves the ArabiaBeds Partner API** v1: content, geography, search, booking, messaging and webhooks, over **REST and
   gRPC**, with signed requests or OAuth 2.0 access tokens, and test keys that reach no supplier.
3. **Serves the partners portal**: the screens of our own staff under `/admin` (suppliers, clients and credit, partner keys,
   geography, mapping, back office, retail, session log), and what developers of partners need under `/dev`.
4. **Serves the retail site**, the booking product for travel agencies, on a host of its own: agencies below agencies,
   credit and ledger, card payments, offers, vouchers, reports, disputes and support.
5. **Finds what is the same at two suppliers**: hotels, rooms and destinations, as console commands beside the server.

It is the Go service `booking-engine` rewritten on
[Laravel for Rust](https://laravel.com/rust/docs/installation), mainly for its memory, and works on the same database.

> **Status: written, not live.** Everything above answers like the Go service in every recorded comparison, and nothing
> here serves customers yet. The integrations with suppliers are not part of this repository, and the service that will
> stand between them and this engine does not exist yet, so a real search finds no rooms. What has to be there first is at
> the top of [`docs/DEPLOY.md`](docs/DEPLOY.md).

---

## Start here

Five files, in this order:

1. **this file**: what the program does, how to start it, where things are;
2. [`CLAUDE.md`](CLAUDE.md): the rules, and the traps that the code does not show;
3. [`docs/CODEMAP.md`](docs/CODEMAP.md): which file to open for what;
4. [`docs/TESTING.md`](docs/TESTING.md): which tests need what, and how the comparison with Go works;
5. [`docs/DIFFERENCES-FROM-GO.md`](docs/DIFFERENCES-FROM-GO.md): where this engine answers differently on purpose. Read it
   before you repair a difference.

## Quick start

You need Docker and Rust 1.100, the compiler of the [`Dockerfile`](Dockerfile). Node is only for the React files, which no
page uses yet.

⚠️ **Never put the address of the live database into `.env`.** The server writes to whatever it is pointed at, and the
schema is shared with the running Go service.

### With made-up suppliers

The way to search, book and cancel. It runs on a test copy of the catalogue, in a container of this project:

```bash
parity/test-db/up.sh                 # the database, once
parity/test-db/copy.sh               # our copy of the local development data of the Go service (abeds-dev-db), once
parity/goldens/catalogue/clone.sh    # the clone that the tests and this server use, once
cargo test --workspace --test serve -- --ignored
```

| Address | Who can sign in |
| --- | --- |
| `http://127.0.0.1:8124` (portal) | `browser-viewer`, `browser-operator`, `browser-owner` |
| `http://retail.localhost:8124` (retail) | `agent@browser.example` |

[`parity/browser/`](parity/browser/) has the password, and the browser tests that run against this server.

### On a local database

With the people and bookings that are in it:

```bash
cp .env.example .env                 # once
cargo run -- key:generate            # writes APP_KEY into .env
openssl rand -base64 32              # a SUPPLIER_CREDENTIALS_KEY, for a database that nothing was sealed for yet
cargo run
```

- Set `DATABASE_URL`, `SUPPLIER_CREDENTIALS_KEY` and `SESSION_SECRET` in `.env`. On a database that the Go service has
  written to, the last two have to be the ones it used, or no partner key opens and nobody stays signed in.
- The portal is at `http://localhost:8000`. With `RETAIL_HOST=retail.localhost` the retail site is at
  `http://retail.localhost:8000`. gRPC listens on port 9090.
- The names and passwords are those of the Go service on the same database.
- A search finds no rooms, because no supplier is connected.

A wrong setting stops the server at its start and is named in the log.

### Tests

```bash
export PATH=$PWD/parity/test-db/bin:$PATH
cargo test --workspace --test pages                                   # one program, for the edit loop
cargo test --workspace --lib $(parity/test-db/tests.sh without)       # everything that needs no copy of the data
cargo test --workspace $(parity/test-db/tests.sh with)                # the comparisons on real hotel content
```

All programs together take more than 10 GB of disk. The full picture is in [`docs/TESTING.md`](docs/TESTING.md).

### Commands

`cargo run -- <command>`, or `/app/abeds-engine <command>` in the image. `--help` tells the options of each one.

| Command | What it does |
| --- | --- |
| `serve` *(default)* | The portal, the retail site and the partner API over REST on one port, gRPC on another, and the work in the background |
| `partner-keys:import` | Copies the partner keys of `API_CLIENTS` into the database, all of them or none. `--dry-run` shows what it would copy |
| `match:all` | `match:hotels`, `match:rooms` and `match:destinations`, one after the other until one fails |
| `match:hotels` | Finds the hotels that two suppliers both sell and merges the certain ones. The others wait for an operator |
| `match:rooms` | The same for the rooms inside every hotel |
| `match:destinations` | Finds which region of one supplier a zone of another one is, by the hotels both sell there |
| `match:annotate` | Writes down anew what speaks for the pairs that wait already. Decides nothing |
| `match:hotel-list` | Finds the hotels of a new supplier's list among ours and makes a workbook of the result |
| `evidence:hash-photos` | Gives the photos of properties numbers, so that the matching knows a photo again |
| `evidence:import-buildings`, `evidence:find-buildings` | Reads the buildings of the open map, and finds the one each property stands in |
| `evidence:import-places`, `evidence:find-places` | The same for the lodging places of a map |
| `session-log:backup`, `session-log:prune` | Copies what has changed in the session log, and deletes the days past their time |
| `baseline:adopt` | Marks a database that the Go service has made as being at our first schema. Once, before the first `migrate` |
| `migrate` | Runs each new migration once. **Not on the live database** until the Go service is retired |
| `migrate:fresh` | Refused everywhere: it would delete the tables of every project in the database |

**A merge cannot be undone**, so look at the result of `--dry-run` before you start a matching job.

## Documentation map

| Document | Contents |
| --- | --- |
| [`CLAUDE.md`](CLAUDE.md) | The rules and traps of this repository |
| [`AGENTS.md`](AGENTS.md) | How code is written here: conventions, commands, the framework's skills |
| [`docs/CODEMAP.md`](docs/CODEMAP.md) | Where things are: sites, routes, concepts, tables, commands |
| [`docs/TESTING.md`](docs/TESTING.md) | The tests, the recordings of Go, the databases they need |
| [`docs/ENFORCED-RULES.md`](docs/ENFORCED-RULES.md) | Which rule is held by which test, and which by none |
| [`docs/DIFFERENCES-FROM-GO.md`](docs/DIFFERENCES-FROM-GO.md) | Where this engine differs from the Go service on purpose, and why |
| [`docs/DEPLOY.md`](docs/DEPLOY.md) | The image, the settings, running beside the Go service, moving customers |
| [`crates/README.md`](crates/README.md) | What each crate owns and which Go package it replaces. Most crates have a README of their own |
| [`parity/README.md`](parity/README.md) | The proof that this engine answers like the Go one |
| [`.env.example`](.env.example) | Every setting, with what it is for |
| `/dev` in the portal | The OpenAPI document, the Postman collection, the proto files and the .NET SDK for partners |

The authoritative contract of the Partner API is `docs/API-CONTRACT.md` of the Go repository until that service is retired.
There is one copy on purpose.

## Sites and signing in

The host of a request decides which site answers, and nothing of another site is there.

| Site | Host | Who signs in, and how |
| --- | --- | --- |
| Partner API, `/client/v1` | the portal's, and gRPC on its own port | A partner's key: a signature on every request, or an access token |
| Portal, `/admin` and `/dev` | `APP_URL` | A portal account with a role: `viewer`, `operator` or `platform_owner` |
| Internal Control API, `/internal/v1` | the portal's | A portal session, or a token `abeds_int_…` with a scope |
| Retail, `/retail/v1` | `RETAIL_HOST` | A user of an agency |
| Session log | `SESSION_LOG_HOST` | A portal account |

These are four systems, and none of them accepts what another has issued.

**Partners** sign a request with `SHA512(key + secret + timestamp)`, or exchange the key and the secret at
`POST /client/v1/oauth/token` for a token that is valid for an hour. The keys are rows in the database: operators make,
rotate, disable and enable them at Clients & credit. **Each client is a tenant**: a booking of somebody else answers `404`,
like one that does not exist. A **test** key runs through the same checks, but no supplier is asked and nothing is stored.

The formats of cookies, password hashes, signatures and tokens are the Go service's, so whoever moves stays signed in.

## Suppliers

No supplier protocol is implemented here. The integrations live in a library of their own, and the engine sees one
interface: search, revalidate, create, retrieve, cancel ([`crates/supplier`](crates/supplier/src/lib.rs)). Development and
tests use made-up suppliers behind the same interface.

What this repository does look after is who the suppliers are: their profiles, credentials (sealed), accounts and terms,
and which client or agency may be served by which supplier ([`crates/registry`](crates/registry/)).

**A mapping finds the price, never the product.** Hotels and rooms of several suppliers are merged only to find the best
price. What a customer reads about a hotel is the content of the supplier whose price won.

## Database

PostgreSQL with PostGIS, schema `own_portal`, shared with the Go service on the live system.

- **Until the Go service is retired, only the Go service changes the live schema.** This one starts from a baseline of it
  ([`crates/db`](crates/db/README.md#baseline)).
- Migrations are the framework's: each file runs once and is recorded. None runs at the start of the server.
- Every statement against `own_portal` is in [`crates/db`](crates/db/), as SQL through the framework's database layer.
- Whatever writes money takes a transaction as an argument, because the framework repeats a statement outside of one when
  a connection is lost.

## Repository layout

```
src/                  the Laravel application
  app.rs              puts everything together: database, routes, middleware, background work
  routes/             one file for each site
  http/handlers/      what answers the portal (operator, developer) and the retail site
  http/middleware/    what stands in front, and the door to the partner API
  services/           what the crates get from the settings, and what runs in the background
  config/             the settings, one file for each subject
  console/            the commands
crates/               the engine by domain
  foundation/         ids, money, JSON like Go's, the error envelope, sealing. No I/O
  db/                 every statement against own_portal, transactions, locks
  auth/               the four ways to sign in, partner keys and tokens
  supplier/           what the engine asks of a supplier
  search/             place, hotels, suppliers, content, page; and the streamed search
  content/            what one supplier says about a hotel, and destination suggestions
  booking/            quote, hold, book, change, cancel, follow up, partner events
  payments/           Stripe and Checkout.com behind one interface
  partner-api/        the frozen v1: REST, event streams and gRPC
  retail/             agencies, prices, ledger, bookings, papers, e-mails, reports, support
  registry/           the suppliers of an organization, as our staff looks after them
  matching/           which hotels and rooms are the same. Pure functions
  mapping/            the jobs around the matching, and what operators decide
  photos/             the photos of hotels at our own address
  webhooks/           telling clients about their bookings
  salesforce/         Cases for our staff
  sessionlog/         everything that was said in a search, a quote and a booking
resources/web/        the pages, taken from the Go service as they are
resources/developer/  what developers of partners download
proto/                the frozen abeds.v1
parity/               recordings of the Go service and what compares them
scripts/              exports of the open map, and the settings of a hotel list
tests/                the tests of the application
docs/                 see the documentation map
```

## Architecture

**One process, three doors.** The framework serves the pages. The partner API stands in front of it with its own router,
because the framework would change what a partner sends, and it does no gRPC.

```mermaid
flowchart LR
  PARTNER["partner's program"] -->|"REST /client/v1"| V1["crates/partner-api<br/>axum"]
  PARTNER -->|"gRPC abeds.v1"| GRPC["crates/partner-api<br/>tonic"]
  STAFF["our staff"] -->|"portal, /internal/v1"| APP["src<br/>Laravel for Rust"]
  AGENT["travel agent"] -->|"retail host"| APP
  V1 --> CORE
  GRPC --> CORE
  APP --> CORE
  subgraph CORE["the engine, crates/"]
    SEARCH["search"]
    BOOKING["booking"]
    RETAIL["retail"]
    REGISTRY["registry"]
  end
  CORE --> DB[("own_portal")]
  CORE --> SUP["crates/supplier<br/>one interface"]
  SUP -.->|"not in this repository"| LIB["the suppliers"]
```

**Search.** The suppliers are asked all at once, and each only for its own hotel codes. An offer is kept once, and the page is
worked out from it whenever somebody asks:

```mermaid
flowchart LR
  REQ["a place, a point<br/>or hotel ids"] --> PLACE["place.rs<br/>our hotels there"]
  PLACE --> PLAN["plan.rs<br/>who may be asked for what"]
  PLAN --> FAN{"fanout.rs"}
  FAN --> S1["supplier A"]
  FAN --> S2["supplier B"]
  S1 --> POOL["pool.rs<br/>each offer once"]
  S2 --> POOL
  POOL --> PAGE["page.rs<br/>best price, content of the winner,<br/>filters, facets, one page"]
  POOL --> REG["registry.rs<br/>rate_id for the quote, 15 minutes"]
  PAGE --> OUT["answer, or a stream of what changed"]
```

**Booking.** Every attempt is a row before the supplier is asked. What a supplier may have booked is looked up afterwards and
never cancelled by itself:

```mermaid
flowchart TB
  Q["quote.rs<br/>the supplier confirms the price"] --> H["a hold: one token, one client, no longer than the offer"]
  H --> C["create.rs<br/>checks, credit reserved, row BOOKING"]
  C --> S["the supplier's create"]
  S -->|booked| OK["CONFIRMED or PENDING"]
  S -->|refused| NO["FAILED, credit given back"]
  S -->|no answer| F["follow_up/<br/>asks the supplier until it is known"]
  F --> OK
  F --> NO
  F -->|still unknown| I["incident: a Case for our staff"]
  OK --> E["partner events, in the same transaction"]
```

## Memory

Memory is the main reason for this rewrite. What a server holds grows with the searches of the last minutes, and every part
of it has a limit: the table is in [`docs/DEPLOY.md`](docs/DEPLOY.md#memory). In the measurement of
[`parity/search-memory`](parity/search-memory/) 16 kept portal searches take 245 MB here and 815 MB in the Go service of
that day. Most of the gain comes from keeping every offer once, the rest from the language.

## Beside the Go service

Both services stay up until the last customer has moved, and the Go service goes on changing meanwhile.

- `parity/go-changes.sh ../booking-engine` lists what has changed there since each part here was written from it. It has
  to report nothing before a customer moves.
- Some background work may run in only one of the two:
  [`docs/DEPLOY.md`](docs/DEPLOY.md#what-only-one-of-them-may-do) has the switches.
- A partner moves by its API key, at once and without a deploy, and moves back in the same way.
