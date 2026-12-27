# quote goldens

What the Go service answers when a client confirms a price it has found, and what it stores.

| File | Holds | Read by |
| --- | --- | --- |
| `quotes.jsonl.gz` | 300 searches with 3,953 quotes of what they found, 998 of them over gRPC too; 1,198 are confirmed, 771 of those stored and 427 in test mode | `crates/partner-api/tests/quote.rs` |

Every line is one search with the quotes of what it found: single rates, rates per room, the older form
with `property_id` and `room_id`, mixtures of two searches, and requests that are refused. For each quote
it keeps the answer over REST and, where the request can be written as one, over gRPC, the questions the
suppliers were asked, and the rows of `live_offer_holds` and `commerce_attempts`.

The ids of offers and the tokens of holds are random. An offer is written as `<the rate id of its
supplier>`, with `+n` for another bed, and a stored state is opened before it is compared. Expiry times
are compared by what is left of them.

The suppliers are the made-up ones of [`../search`](../search/). What a supplier confirms is a function of
the offer alone, and its cases are there on purpose: the same price, a lower and a higher one, a negative
one, another currency, a price that has already run out, no longer refundable, sold out, every way a
supplier can fail, and rooms that are priced one by one, all together, or with one missing.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/). It runs the real
servers of the Go service against the clone, with synthetic keys, and deletes the rows it stored.
