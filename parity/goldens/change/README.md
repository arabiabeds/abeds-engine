# change goldens

What the Go service does when a client moves a booking to another stay, asks what that would cost, or asks
for something small such as another guest name: its answers, the questions and e-mails to the supplier, and
what it leaves in the tables.

| File | Holds | Read by |
| --- | --- | --- |
| `changes.jsonl.gz` | 720 bookings with 4,399 requests: 820 previews, 750 changes, 813 change requests, and what leads to them and follows | `crates/partner-api/tests/change.rs` |
| `rows.sql` | what one booking and its replacement left, as one document | the recorder and the test |
| `clean.sql` | takes the made-up rows out again and gives the suppliers their settings back | the recorder and the test |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

Every line is one old booking, a search at its hotel and the requests that follow, one after the other. In
half of the lines a change that costs the client money is refused (`guarded`). The old bookings are made up,
and both sides write them with the same SQL; 195 lines are in test mode, where the first steps make the old
booking. `before` is SQL that runs before a request: an operator who confirms or cancels, a rate that is
gone, a change that is under way.

`<token n>` stands for the token of the nth quote and `<id n>` for the nth itinerary or change request that
an answer named, because neither is the same twice. For each request there is the answer, the questions the
supplier was asked, the e-mails, the session, and the rows of the bookings, their lines, the change, the
change requests, the incidents and the webhook deliveries. A session has its notes, except for those of the
search, which are recorded with the searches.

What happens at a supplier is written in the sealed state of the line, as in [`../cancel`](../cancel/), and
in the rate, as in [`../create`](../create/). An address at `refused.example` is one the mail provider does
not take. No e-mail leaves: both sides keep them.

The test knows two differences that we want. Go stores for our operations only the kind of a supplier's
error, and we store what the supplier said. A booking that no supplier has is an unavailable supplier for
Go, and has a sentence of its own here.

Two requests at a time, a client that hangs up and a deployment without mail are in
`crates/partner-api/tests/change_alone.rs`.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
