# abeds-engine

The hotel platform rewritten on [Laravel for Rust](https://laravel.com/rust/docs/installation):
supplier content, matching, search, booking, the partner API, the partners portal and the agency
product.

**Status: search, bookings, the partner API, the retail site, the portal and the matching jobs are written and answer
like the Go service in every recorded comparison.** Nothing here serves customers yet. What is left and
the open decisions are in [`docs/YOL-HARITASI.md`](docs/YOL-HARITASI.md) and [`docs/SORULAR.md`](docs/SORULAR.md)
(Turkish).

## Layout

| Path | What it holds |
| --- | --- |
| [`crates/`](crates/) | The engine by domain: search, booking, matching, agencies, the partner API, the database |
| [`parity/`](parity/) | Proof that this engine answers like the Go one |
| `docs/` | Roadmap, every question with its options and my choice, what is wrong in the Go service ([`GO-FINDINGS.md`](docs/GO-FINDINGS.md)), and how to ship this one ([`DEPLOY.md`](docs/DEPLOY.md)) |
| `src/`, `tests/` | The Laravel application: the portal, the retail site, the commands and what runs in the background. It serves the partner API too |
| [`resources/web/`](resources/web/) | The pages, taken from the Go service as they are |
| [`crates/db/database/migrations/`](crates/db/) | The migrations. `make:migration` writes to `database/migrations`: move the file here |
| `proto/` | The frozen `abeds.v1` definitions, copied from the Go service |

## Look at it

**On a local database**, with the people and bookings that are in it:

    cp .env.example .env    # once: APP_KEY, SUPPLIER_CREDENTIALS_KEY, SESSION_SECRET, DATABASE_URL
    cargo run

The portal is then at `http://localhost:8000`, and with `RETAIL_HOST=retail.localhost` the agency product at
`http://retail.localhost:8000`. The names and passwords are those of the Go service on the same database. A search finds no
rooms there, because the suppliers are not part of this project. Never put the address of the live database into `.env`.

**With made-up suppliers**, to search, book and cancel:

    docker start abeds-engine-db
    cargo test --workspace --test serve -- --ignored

The portal is then at `http://127.0.0.1:8124` and the agency product at `http://retail.localhost:8124`, on a test copy
of the catalogue. [`parity/browser/`](parity/browser/) has the names and the password, and
[`parity/`](parity/README.md) the way to that copy.

The current system is `booking-engine` with `supplier-integrations-library`. Both stay in service
until the last phase.
