# follow-up goldens

What the Go service does with bookings that no request finishes: creates whose answer never came, creates that
failed while the supplier may have booked, and changes that wait for a hotel. For every pass there is what the
suppliers were asked and what is in the tables afterwards.

| File | Holds | Read by |
| --- | --- | --- |
| `follow_ups.jsonl.gz` | 1,260 stories with 2,537 passes | `crates/partner-api/tests/follow_up.rs` |
| `rows.sql` | everything a pass left, as one document | the recorder and the test |
| `clean.sql` | takes the made-up rows out again | the recorder and the test |

Every line is one story: rows that both sides write with the same SQL (`setup`), then one to four passes. A
pass is `open`, for the creates whose answer never came, or `rest`, for the failed creates and the changes. In
the first 860 stories there are only creates, in the last 400 changes as well, and in the last 200 of these a
change that costs the client money is refused (`guarded`).

What is due depends on the age of a row, so ages are written relative to the clock of the database. Between two
passes the rows are made older by two minutes or two hours. All ages are multiples of five seconds and
`rows.sql` rounds to that, which leaves some seconds for a slow machine.

What a lookup finds is written in the sealed state of the line (`retrieve`), and so is what a cancellation
answers: see [`../cancel`](../cancel/). `<session>` stands for the session of the create, whose last steps are
recorded at the end of the story.

The test knows one difference, which the cancellations have too: Go has no answer for a cancelled booking with
a room that is not, and we say that there is nothing to cancel.

Two servers at a time, somebody who settles an attempt during its lookup and a crowd of waiting changes are in
`crates/partner-api/tests/follow_up_alone.rs`.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
