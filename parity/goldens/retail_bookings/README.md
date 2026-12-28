# retail bookings goldens

What the Go service answers when agents quote and book on credit, what it asks the supplier, and every row it leaves.

| File | Holds | Read by |
| --- | --- | --- |
| `bookings.jsonl.gz` | 302 searches in 1,828 requests: 677 quotes (386 given), 453 bookings (139 made), lists, single bookings and changes of the guest | `tests/retail_bookings.rs` |
| `rows.sql` | what one booking left: its row, the ledger of the whole chain, the platform's booking and its disputes | the recorder and the test |
| `clean.sql` | takes the made-up agencies out again with everything they offered and booked | the recorder and the tests, also those of `../retail_cancel` |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

Every line is one search with what was done with it: one rate for the party or one for every room, right and wrong
combinations, good and bad guests, a chain without credit at any of its levels, a quote used twice or by somebody else,
and bookings read by those above, below and beside the agency. `before` is SQL that both sides run first, for example
what the platform's follow-up finds out about a create nobody had an answer for. A line without a user is SQL that runs
between two searches, such as another default markup. At the end of a line are the sessions of its log.

The agencies, their users and the guests are made up, and the suppliers are those of [`../search`](../search/). The ids
of bookings start over with `clean.sql`, so both sides give the same ones. Everything else that is new each time is
masked by the test. It knows two differences that we want: Go loses the board of a room that the supplier does not
repeat, and shows the deadline of a supplier at the supplier's own offset, where we show the same moment in UTC.

The recorder and `clean.sql` also serve [`../retail_change`](../retail_change/), [`../retail_mail`](../retail_mail/) and
[`../retail_api`](../retail_api/). In the last one agencies work with the bookings of an API client they are linked to: a
step names the itinerary of such a booking in `client`, and `client_rows` holds its rows.

What a recording cannot show is in `tests/retail_bookings_alone.rs` (two at a time, an agent who closes the page) and
`tests/retail_settling.rs` (what a crash left behind).

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/). The stays lie in June 2027: from
May 2027 on the recorder needs later ones.
