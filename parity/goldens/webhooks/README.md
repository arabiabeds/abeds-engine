# webhooks goldens

What the Go service answers, and what it stores, when a client manages its webhook, reads its deliveries and
notifications, or makes up a notice of a supplier.

| File | Holds | Read by |
| --- | --- | --- |
| `webhooks.jsonl.gz` | the time of the recording, then 1,375 requests over REST and gRPC | `crates/partner-api/tests/webhooks.rs` |
| `clean.sql` | takes out everything a story writes, and lets the ids of deliveries begin at the same number | the recorder and the test |
| `rows.sql` | subscriptions, deliveries, notifications, messages, bookings and lines as one document | the recorder and the test |

The requests form stories. One that begins with `clean` in `before` starts from empty tables, the ones after it
build on each other. After every request that can write, `rows` has what is in the tables then.

No name is ever looked up: the recorder and the test share a made-up name service, and nothing is sent. What a
delivery looks like on the wire, and when it is repeated, is tested in `crates/webhooks/tests/deliveries.rs`
against a listener on this machine.

Ids, secrets, made-up confirmation numbers and the times of the recording are hidden by the test.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
