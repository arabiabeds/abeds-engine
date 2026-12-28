# refund goldens

What a client gets back by our own terms when it cancels: `internal/booking/cancel_policy.go`.

| File | Holds | Read by |
| --- | --- | --- |
| `refunds.jsonl.gz` | 6,000 made-up bookings, each cancelled as a whole and room by room at a made-up moment | the test in `crates/booking/src/refund.rs` |

The windows, deadlines and moments lie within a few days of each other and often on the same second, so that
the borders are hit. Each booking also has the schedule an agency is shown: from when on how much comes back. Amounts are in four currencies, one of which has no rate. Some moments cannot be read,
some rooms have no price, some bookings no rooms, and some rooms are cancelled already.

Record it with `record.sh`. It needs no database.
