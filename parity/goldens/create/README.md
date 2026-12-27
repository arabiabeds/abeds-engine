# create goldens

What the Go service answers when a client books a price it was quoted, what it tells the supplier, and
every row it leaves.

| File | Holds | Read by |
| --- | --- | --- |
| `creates.jsonl.gz` | 804 cases with 1,342 creates, 286 of them over gRPC; 331 are answered with a booking | `crates/partner-api/tests/create.rs` |
| `rows.sql` | what the creates of one key left in the tables, as one document | the recorder and the test |
| `clean.sql` | takes the bookings of the synthetic keys out again | the recorder and the tests |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

Every line is one key with a search, its quotes and its creates: good and bad guests, a token that is
missing, unknown, expired, claimed or of another client, a credit limit, a suspended client, webhook
subscriptions, the same create again right away and minutes later, and the same `client_reference` for
another quote. `before` is SQL that both sides run first, for example to let time pass. For each create it
keeps the answer, the questions the supplier was asked, the rows of the bookings, lines, attempts,
disputes, incidents, webhook deliveries and credit reservations, and at the end the session log.

Ids, keys and moments are recorded as they were, and the test masks them on both sides. It knows three
differences that we want: Go loses the board of a room that the supplier does not repeat, shows the
supplier's own rate id over gRPC, and has no word for a status it does not store.

The suppliers are the made-up ones of [`../search`](../search/). What they answer to a create is a function
of the offer alone (`parity_made_up_book.go` and `crates/search/tests/made_up/book.rs`): booked, pending,
at another price or in another currency, refused with and without a reference, every way to be ambiguous,
and every answer to the question what became of it.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/). Unlike the quotes it
runs on the real clock, because the database checks when a hold expires. The stays lie in June 2027: from
May 2027 on the recorder needs later ones.
