# partner-api

The frozen Client API v1: REST, Server-Sent Events and gRPC (`abeds.v1`).

- Built on `axum` and `tonic` directly. The framework's input trimming, empty-string-to-null
  conversion, validation answers and security headers never touch these routes.
- [`Api`](src/api.rs) puts one deployment together: the REST router and the gRPC services of the modules it
  serves. The application starts both servers with it.
- What an answer says is worked out once, for both: `src/search.rs`, `src/booking.rs`, `src/content.rs` and
  the others beside them. `src/rest` and `src/grpc` only read requests and write answers.
- `src/rest` also holds the gateway (paths, headers, compression, log), sign-in and the session log,
  `src/grpc.rs` the same for gRPC.

| Endpoints | REST | gRPC | Compared with the Go service in |
| --- | --- | --- | --- |
| Search, with streams | yes | yes | `tests/search.rs`, `tests/search_grpc.rs` |
| Quotes, bookings, cancellations, changes | yes | yes | `tests/quote.rs`, `create.rs`, `bookings.rs`, `cancel.rs`, `change.rs` |
| Messages about a booking | yes | yes | `tests/messages.rs` |
| Subscriptions and notifications | yes | yes | `tests/webhooks.rs` |
| Hotel content, geography, counters | yes | yes | `tests/content.rs` |
| Health, exchange rates | yes | not part of the contract | `tests/content.rs` |

What the recordings cannot show, such as two requests at the same moment or a client that hangs up, is in the tests
that end in `_alone.rs`.

`PARTNER_REQUESTS_PER_MINUTE` limits what one key may send, over REST and gRPC together. The answer beyond it is the
`429 rate_limited` of the contract, with the time to wait. It is off by default, and what belongs to a booking is never
refused.

A deployment can name images by our own address instead of the supplier's (`PartnerImages`), for partners
only. What stands behind those addresses is in [`photos`](../photos/).

Anything that would break an integration ships as v2 beside v1.
