# bookings goldens

What the Go service answers when a client lists, reads and corrects bookings that exist, and what a
correction leaves.

| File | Holds | Read by |
| --- | --- | --- |
| `bookings.jsonl.gz` | 1,588 requests, 394 of them over gRPC | `crates/partner-api/tests/bookings.rs` |
| `clean.sql` | takes the made-up bookings out again | the recorder and the test |

The first line has the moment of the recording and the SQL that writes 160 bookings, their links to
replacements and two webhook subscriptions. Both sides run the same SQL. The bookings are made up, so that
every form a row can have is there: all statuses, several rooms with cancelled ones among them, documents
that are missing or JSON `null`, suppliers that can do nothing or are unknown, and bookings of three
clients, of the portal and of the retail side.

Every other line is one request: lists with all filters, orders and limits, single bookings as their
owner, an operator and somebody else read them, notifications, and corrections. For a correction it also
has the row and the events of the client afterwards, and for what is logged the session.

The portal asks only for hotels that made-up bookings have. The clone holds real bookings too, and no
guest of those belongs in this file.

The test runs with the clock of the recording, because the made-up stays of test mode count from today.
It knows one difference that we want: Go shows the supplier's own rate id over gRPC.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
