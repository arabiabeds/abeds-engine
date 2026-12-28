# messages goldens

What the Go service answers when a client reads the conversation about a booking or writes to it, and what it
stores.

| File | Holds | Read by |
| --- | --- | --- |
| `messages.jsonl.gz` | how the bookings are made, then 687 requests over REST and gRPC | `crates/partner-api/tests/messages.rs` |
| `clean.sql` | takes the made-up bookings out again | the recorder and the test |

The first line has the time of the recording and the SQL that writes the bookings and their conversations, which
are made up. Every other line is one request: the caller, the answer, the session and, after a sent message, the
rows it added. Both sides take those rows out before the next request, so no request depends on another.

Go makes up the ids of its messages, and the times are those of the recording. The test hides both. The rules of
the times have their own tests in `crates/booking/src/messages.rs`.

A `sender_name` that is too long is not in here: Go answers that the server failed, we refuse the request.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
