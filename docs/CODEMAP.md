# CODEMAP

Where things are. The rules and traps are in [`CLAUDE.md`](../CLAUDE.md), what each crate owns is in
[`crates/README.md`](../crates/README.md), and every file says at its top what it holds. This file only says which one to
open.

**How to use it:** find the concept, open the first file that is named, and follow the references from there. Change this file
in the same pull request when you add, rename or move something it lists.

Paths below `crates/` are written without `src/`: `booking/cancel/whole.rs` is `crates/booking/src/cancel/whole.rs`.

## 1. Entry points

| What | Where | Notes |
| --- | --- | --- |
| The program | `src/main.rs` | the server without arguments or with `serve`, and every command |
| Putting it together | `src/app.rs` | database, routes, middleware, errors, services, background work |
| Services out of the settings | `src/services/` | one file for each: `search.rs`, `bookings.rs`, `retail.rs`, `partner_api.rs`, `sign_in.rs`, … |
| Settings | `src/config/`, [`.env.example`](../.env.example) | one file for each subject, one section for each |
| Hosts and sites | `src/config/sites.rs` | which host has the portal, the retail site, the session log |
| The door to the partner API | `src/http/middleware/partner_api.rs` | in front of all other middleware |
| gRPC server | `crates/partner-api/src/server.rs`, started in `src/services/partner_api.rs` | its own port, `GRPC_PORT` |
| Commands | `src/console/` | `partner_keys.rs`, `database.rs`, `session_log.rs`, `matching/`, `evidence/` |
| The application of the tests | `src/testing.rs` | takes every key of an outside service away |

### Work in the background

All of it is started in `src/app.rs`, whose head says how often each runs and what switches it on.

| Work | Leads to |
| --- | --- |
| Partner keys, supplier rules and exchange rates that another process has changed | `src/services/sign_in.rs`, `src/services/search.rs` |
| Exchange rates from their source | `src/services/exchange_rates.rs` |
| Booking events to the servers of clients | `src/services/webhooks.rs`, `crates/webhooks/` |
| Creates without an answer, waiting changes, Cases for our staff | `src/services/bookings.rs`, `booking/follow_up.rs`, `booking/escalations.rs` |
| Bookings, card payments and Cases of agencies | `src/services/retail.rs` |
| Old searches, photos, counts of the mapping, session log | `src/services/search.rs`, `photos.rs`, `mapping.rs`, `session_log.rs` |

## 2. Addresses and what answers them

`cargo run -- route:list` lists the routes of the framework. The partner API has a router of its own.

### Partner API: `/client/v1`, the older `/api/v1`, gRPC `abeds.v1`

What an answer says is worked out in the file beside the two folders, once for both.

| Area | REST | gRPC | Shared |
| --- | --- | --- | --- |
| Search, with streams | `partner-api/rest/search.rs` | `partner-api/grpc/search.rs` | `partner-api/search.rs` |
| Quotes, bookings, cancellations | `partner-api/rest/booking.rs` | `partner-api/grpc/booking.rs` | `partner-api/booking.rs` |
| Changes and change requests | `partner-api/rest/change.rs` | `partner-api/grpc/booking.rs` | `partner-api/change.rs` |
| Messages | `partner-api/rest/messaging.rs` | `partner-api/grpc/messaging.rs` | `partner-api/messaging.rs` |
| Webhooks | `partner-api/rest/webhooks.rs` | `partner-api/grpc/webhooks.rs` | `partner-api/webhooks.rs` |
| Content, geography | `partner-api/rest/content.rs`, `geography.rs` | `partner-api/grpc/content.rs`, `geography.rs` | `partner-api/content.rs`, `geography.rs` |
| Access tokens | `partner-api/rest/oauth.rs` | none | `auth/access_token.rs` |
| Health, exchange rates, counters | `partner-api/rest/meta.rs` | none | |

| What surrounds a request | Where |
| --- | --- |
| Paths, headers, compression, log | `partner-api/rest/gateway.rs` |
| Who is calling, which modules a key has | `partner-api/rest/guard.rs`, `auth/partner.rs` |
| Reading the query and the body as Go does | `partner-api/rest/input.rs`, `foundation/decode.rs` |
| The types of the answers, in the order of the contract | `partner-api/v1/` |
| Which endpoints a deployment has | `partner-api/api.rs`, setting `ENABLED_MODULES` |
| The proto files | `proto/abeds/v1/` |

### Portal and Internal Control API

Routes: `src/routes/portal.rs` (pages, `/dev`, photos) and `src/routes/operator.rs` (`/portal`, `/internal/v1`, `/metrics`).
Handlers: `src/http/handlers/operator/`, one file for each resource.

| Area | Address | Handlers | Leads to |
| --- | --- | --- | --- |
| Signing in | `/portal/login`, `/portal/me` | `session.rs`, `me.rs` | `auth/portal.rs` |
| Accounts, tokens | `/internal/v1/portal-users`, `/tokens` | `portal_users.rs`, `portal_user_password.rs`, `tokens.rs` | `auth/accounts.rs`, `auth/internal.rs` |
| Partner keys | `/internal/v1/partner-keys` | `partner_keys.rs`, `partner_key_secret.rs`, `partner_key_activity.rs`, `partner_key_events.rs` | `retail/partner_keys.rs`, `auth/client/turn.rs` |
| Clients, credit, link to an agency | `/internal/v1/clients` | `clients.rs`, `client_payments.rs`, `client_link*.rs` | `retail/clients.rs`, `retail/client_link.rs` |
| Who may be sold which supplier | `…/supplier-access` | `supplier_access.rs`, `supplier_access_history.rs` | `registry/access.rs` |
| Suppliers, profiles, credentials, accounts | `/internal/v1/suppliers`, `/supplier-accounts` | `suppliers.rs`, `supplier_*.rs` | `registry/` |
| Search and booking for somebody else | `/internal/v1/search`, `/act-as` | `search/`, `act_as/` | `search/act_as.rs`, `retail/on_behalf.rs` |
| Back office | `/internal/v1/backoffice` | `back_office/` | `booking/back_office.rs` |
| Geography, taxes | `/internal/v1/geography`, `/mapping/taxes` | `geography/`, `taxes/` | `db/geography.rs`, `db/tax_names.rs` |
| Mapping | `/internal/v1/mapping` | `mapping/` | `mapping/hotels.rs`, `rooms.rs`, `destinations.rs`, `decisions.rs`, `imports.rs` |
| Agencies, invoices, disputes | `/internal/v1/retail` | `agencies.rs`, `agency_*.rs`, `invoices.rs`, `booking_invoice.rs`, `disputes.rs`, `retail_settings.rs` | `retail/operator.rs`, `retail/invoices.rs` |
| Session log | `/internal/v1/sessions` | `session_log/` | `sessionlog/store/read.rs` |
| Who may load photos | `/internal/v1/cdn` | `photo_ranges.rs`, `photo_usage.rs` | `photos/visitors.rs` |
| For developers of partners | `/dev` | `src/http/handlers/developer/` | `auth/developer_keys.rs`, `resources/developer/` |
| Measurements | `/metrics` | `metrics.rs` | `foundation/metrics.rs`, `src/http/middleware/measurements.rs` |

What the handlers have in common (who asks, roles, reading a body) is in `src/http/operator.rs`.

### Retail site

Routes: `src/routes/retail.rs`. Handlers: `src/http/handlers/retail/`. In common: `src/http/retail.rs`.

| Area | Handlers | Leads to |
| --- | --- | --- |
| Signing in, own account | `session.rs`, `me.rs`, `my_password.rs` | `auth/retail.rs`, `retail/users.rs` |
| Agencies, users, credit, ledger, logo | `agencies.rs`, `users.rs`, `credit.rs`, `ledger.rs`, `logo.rs` | `retail/agencies.rs`, `retail/credit.rs`, `retail/logos.rs` |
| Search, its events, one hotel | `searches.rs`, `search_events.rs`, `hotels.rs`, `hotel_rooms.rs` | `retail/search.rs`, `retail/search/` |
| Quote and booking | `quotes.rs`, `bookings.rs` | `retail/quote.rs`, `retail/bookings/create.rs` |
| Cards | `card_payments.rs`, `payment_cards.rs`, `payment_booking.rs`, `payment_notices.rs` | `retail/payments.rs`, `retail/payments/`, `crates/payments/` |
| Cancellation, change | `booking_cancellation.rs`, `booking_change.rs` | `retail/bookings/cancel.rs`, `retail/bookings/change.rs` |
| Voucher, proforma, invoice | `booking_voucher.rs`, `booking_proforma.rs`, `booking_invoice.rs` | `retail/documents/`, `retail/invoices.rs` |
| Offers | `offers.rs`, `offer_*.rs` | `retail/offers.rs`, `retail/documents/offer.rs` |
| Bookings of a linked API client | `api_booking*.rs` | `retail/api_bookings.rs`, `retail/api_bookings/` |
| Reports and files | `report.rs`, `report_export.rs`, `booking_export.rs`, `ledger_export.rs` | `retail/reports.rs`, `retail/reports/table.rs` |
| Disputes, support | `disputes.rs`, `dispute_*.rs`, `support_*.rs` | `retail/disputes.rs`, `retail/support.rs`, `retail/cases.rs` |

### The pages themselves

`resources/web/` holds them, `src/http/web_files.rs` reads them and names each file by its content. They are copies: see
`parity/web.sh`. The React screens of the framework (`resources/js/`, `src/routes/web.rs`) have no page yet.

## 3. Concepts

### Search

| Concept | Where |
| --- | --- |
| A search from the request to the answer | `search/service.rs` |
| What a caller searches for | `search/request.rs` |
| A place becomes a list of hotels | `search/place.rs`, `db/destinations.rs`, `db/hotels.rs` |
| Which supplier is asked for what | `search/plan.rs`, `search/access.rs`, `search/connections.rs` |
| Asking all suppliers at once, and until when | `search/fanout.rs` |
| Offers, each kept once | `search/intake.rs`, `search/pool.rs`, `search/answers.rs` |
| Pages, sorting, filters, facets | `search/page.rs`, `search/filter.rs`, `search/facets.rs` |
| Which supplier wins | `search/priority.rs`, `search/hotel.rs`, `search/rooms.rs` |
| A search that answers while its suppliers do | `search/live.rs`, `search/stream.rs` |
| Kept searches of the portal | `search/run.rs` |
| Offers that can still be quoted | `search/registry.rs` |
| Hotels of a place, remembered | `search/candidate_cache.rs` |
| Rates of a test key | `search/sandbox.rs` |
| Currencies, taxes | `search/fx.rs`, `search/tax_labels.rs` |

### Booking

| Concept | Where |
| --- | --- |
| Quote and hold | `booking/quote.rs`, `booking/selection.rs`, `db/holds.rs` |
| Create | `booking/create.rs`, `booking/live.rs`, `db/creates.rs` |
| A create that is sent twice | `booking/retry.rs` |
| Our margin | `booking/margin.rs`, `db/markup_rules.rs` |
| The credit of a client | `booking/credit.rs`, `db/credit.rs` |
| Cancelling, whole or by room | `booking/cancel.rs`, `booking/cancel/whole.rs`, `booking/cancel/rooms.rs` |
| What a client gets back | `booking/refund.rs` |
| Moving a booking to another stay | `booking/change.rs`, `booking/follow_up/changes.rs` |
| Small wishes, by e-mail to the supplier | `booking/change_request.rs` |
| Answers that never came | `booking/follow_up/open.rs`, `booking/follow_up/failed.rs` |
| Cases for our staff | `booking/escalations/`, `crates/salesforce/` |
| Events for the client's own server | `booking/events.rs`, `webhooks/delivery.rs` |
| What a supplier tells us by itself | `booking/supplier_notice.rs` |
| Work that goes on when the client hangs up | `db/to_the_end.rs` |

### Retail

| Concept | Where |
| --- | --- |
| What an agency pays, down the tree | `retail/pricing.rs` |
| Free cancellation of an agency, and its penalty | `retail/terms.rs` |
| The chain of a booking, charged and given back | `db/retail_bookings.rs`, `retail/bookings/cancel/money.rs` |
| How a pending booking ends | `retail/bookings/outcome.rs` |
| Our operator cancels what an agency booked | `retail/bookings/cancel/follow.rs`, `align.rs` |
| E-mails | `retail/letters.rs`, `retail/letters/`, `src/services/mailgun.rs` |
| Words of papers and e-mails, Turkish too | `retail/wording.rs` |
| The assistant | `retail/support/assistant.rs`, `retail/support/tools.rs` |

### Matching

| Concept | Where |
| --- | --- |
| The score of two hotels | `matching/hotel/scorer.rs`, with one file for each signal beside it |
| Which pairs are merged without asking | `matching/hotel/policy.rs` |
| Rooms | `matching/room.rs`, `matching/room/` |
| The jobs | `mapping/hotel_run.rs`, `room_run.rs`, `destination_run.rs`, commands in `src/console/matching/` |
| Merging and detaching | `db/canonical_merges.rs`, `db/canonical_splits.rs` |
| Photos, buildings and places as evidence | `mapping/evidence/`, commands in `src/console/evidence/` |
| The hotel list of a new supplier | `mapping/hotel_list.rs`, `mapping/hotel_list/`, [`scripts/hotel-list`](../scripts/hotel-list/README.md) |

### Everywhere

| Concept | Where |
| --- | --- |
| The error of an API | `foundation/error.rs` |
| JSON like Go's | `foundation/json.rs`, `foundation/decode.rs` |
| Sealing | `foundation/seal.rs` |
| Things kept in memory for their owner | `foundation/shelf.rs` |
| Partner keys that work here | `auth/client.rs`, `auth/client/turn.rs` |
| Slowing down guesses | `auth/throttle.rs` |
| Where a request comes from | `src/http/caller.rs` |
| Session log | `sessionlog/recorder.rs`, `sessionlog/redact.rs`, `src/http/sessions.rs`, `src/http/retail_session.rs` |

## 4. Tables

A table has a file of its name in `crates/db/src`, whose first line names it. The ones that are looked for most:

| Table of `own_portal` | File in `crates/db/src` |
| --- | --- |
| `bookings`, `booking_lines` | `bookings.rs`, `creates.rs`, `cancellations.rs`, `follow_ups.rs`, `booking_lines.rs` |
| `live_offer_holds`, `commerce_attempts` | `holds.rs`, `attempts.rs` |
| `clients`, `client_payments` | `clients.rs`, `credit.rs` |
| `api_credentials` | `api_credentials.rs` (what signs in), `partner_keys.rs` (what operators do) |
| `suppliers` and their profiles, accounts, access, terms | `suppliers.rs`, `supplier_profiles.rs`, `supplier_accounts.rs`, `supplier_access.rs`, `supplier_terms.rs` |
| `properties`, `rooms`, `regions` | `properties.rs`, `rooms.rs`, `regions.rs`, `destinations.rs` |
| Pairs that wait for a decision | `mapping_proposals.rs`, `hotel_proposals.rs`, `room_proposals.rs`, `destination_proposals.rs` |
| `retail_agencies`, `retail_bookings`, `retail_ledger` | `retail_agencies.rs`, `retail_bookings.rs`, `retail_cancellations.rs`, `retail_ledger.rs` |
| `retail_payment_sessions`, `retail_payment_parts` | `retail_payments.rs` |
| `partner_webhook_subscriptions`, `partner_webhook_deliveries` | `webhooks.rs`, `partner_events.rs` |
| `batch_runs` | `batch_runs.rs` |

The schema as a whole is `crates/db/database/schema/postgres-schema.sql`.

## 5. Where to change what

| To change | Open |
| --- | --- |
| Add a setting | `src/config/`, and `.env.example` |
| Add a screen's endpoint | `src/routes/<site>.rs`, a handler file, the crate it leads to |
| Add something to a partner's answer | `partner-api/v1/`, the shared file beside it, `proto/` when gRPC has it too. First read "Partner API v1 is frozen" in `CLAUDE.md` |
| Add a statement | the file of its table in `crates/db/src` |
| Add a table or column | A migration in `crates/db/database/migrations`. Until the Go service is retired it belongs into that repository |
| Add background work | `with_ticks` in `src/app.rs`, its function in `src/services/`, the list at the top of `src/app.rs` |
| Add a command | `src/console/` |
| Change what an e-mail or a paper says | `retail/letters/`, `retail/documents/`, `retail/wording.rs`, `crates/retail/lang/tr.json` |
| Change a page | the Go repository, then `parity/web.sh` |
| Take over a change from Go | `parity/go-changes.sh`, the crate, its goldens, `base` in `parity/go-sources.txt` |

## 6. Tests

[`TESTING.md`](TESTING.md) says how they run. Tests of the application are in `tests/`, those of a crate in
`crates/<crate>/tests/`, and the recordings they read in `parity/goldens/<name>/`.

| Area | Compared with Go | What a recording cannot show |
| --- | --- | --- |
| Partner API: search | `partner-api/tests/search.rs`, `search_grpc.rs` | the same files |
| Partner API: booking | `partner-api/tests/quote.rs`, `create.rs`, `cancel.rs`, `change.rs`, `follow_up.rs` | `partner-api/tests/*_alone.rs` |
| Partner API: the wire | `partner-api/tests/v1_*.rs`, `http_behaviour.rs`, `query.rs` | `partner-api/tests/deployment.rs` |
| Signing in, partner keys | `auth/tests/goldens.rs`, `tests/partner_sign_in.rs`, `tests/partner_keys.rs` | `auth/tests/database.rs`, `tests/partner_keys_in_force.rs` |
| Portal | `tests/operator.rs`, `administration.rs`, `back_office.rs`, `geography.rs`, `act_as.rs` | the same files, and `tests/pages.rs` |
| Retail | `tests/retail_*.rs` | `tests/retail.rs`, `retail_alone.rs`, `retail_bookings_alone.rs`, `retail_payments.rs`, `retail_settling.rs` |
| Search, from the inside | `search/tests/` | `tests/search_setup.rs` |
| Matching | `matching/tests/goldens/`, `mapping/tests/runs/`, `tests/mapping.rs` | `tests/matching.rs`, `tests/evidence.rs` |
| Start, connections, background | none | `tests/startup.rs`, `connections.rs`, `ticks.rs` |
