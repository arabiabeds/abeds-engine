# cancel goldens

What the Go service answers when a client cancels a booking or some of its rooms and when it asks what that
would cost, what it tells the supplier, and what it leaves in the tables.

| File | Holds | Read by |
| --- | --- | --- |
| `cancels.jsonl.gz` | 1,239 bookings with 2,648 cancellations and 1,398 questions, 1,018 of all over gRPC | `crates/partner-api/tests/cancel.rs` |
| `rows.sql` | what the cancellations of one booking left, as one document | the recorder and the test |
| `clean.sql` | takes the made-up bookings out again | the recorder and the test |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

Every line is one booking and the requests about it, one after the other. The bookings are made up, and both
sides write them with the same SQL: with and without rooms, priced per room or only together, all kinds of
terms, several lines, rooms that are cancelled, unknown or claimed already, an open change, no reference, and
accounts that are switched off. `before` is SQL that runs before a request, for example an operator who gives
rooms back. For each request there is the answer, the questions the supplier was asked, the session, and the
rows of the booking, its lines, its rooms, the audit trail and the webhook deliveries.

What happens at a supplier is written in the state of the line itself, as sealed JSON
(`parity_made_up_cancel.go` and `crates/search/tests/made_up/cancel.rs`): every error, an answer without
figures, rooms that are cancelled in part, and answers that break the contract.

The last 302 bookings are in test mode. They are made by a search, a quote and a create that come first.
Their terms count from June 2027: from May 2027 on the recorder needs later stays.

The test knows two differences that we want. Go says that nobody knows whether the booking is cancelled when a
supplier cannot price the cancellation of a room, although nothing was cancelled. And it does not say so when
one supplier of a booking has cancelled and the next one cannot be reached.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
