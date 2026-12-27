# retail cancel goldens

What the Go service answers when the booking of an agency is given back, what it asks the supplier, and every row it
leaves.

| File | Holds | Read by |
| --- | --- | --- |
| `cancels.jsonl.gz` | 1,400 bookings with 4,208 steps: what a cancellation would cost, cancellations by the agency and by operators, and the passes a server makes by itself | `tests/retail_cancel.rs` |
| `agencies.sql` | the made-up agencies, with somebody of every role | the recorder and the test |
| `rows.sql` | what is left of one booking: its row, the ledger of the whole chain, the platform's booking with its lines and rooms, and the record of the operators | the recorder and the test |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

Every line is one booking and what is done to it, one step after the other. The bookings are made up, and both sides
write them with the same SQL: with one room or several, priced by room or only together, with all kinds of terms and
hours of buffer, on request, already cancelled, under review, or cancelled by an operator without the agency having been
told. `before` is SQL that runs before a step, for example an operator who has found out what became of a room.

A step without a user is one of an operator on the portal, over the partner API: a cancellation, or a supplier's notice
that is made up. A step without a request is the pass that a server makes every few minutes. What happens at the supplier
is written in the state of the line itself, as in [`../cancel`](../cancel/).

The test knows two differences that we want. Go does not round the penalty it answers. And a body that is no JSON at all
is refused by the framework in its own words, before a session begins.

The recorder also makes the cancellations of [`../retail_cards`](../retail_cards/), where the bookings were paid by card.

What a recording cannot show is in `tests/retail_bookings_alone.rs`: two cancellations at a time, an agent who closes the
page, and a refund that cannot be written. The made-up rows are taken out with the script of
[`../retail_bookings`](../retail_bookings/).

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/). The stays lie in June 2027: from
May 2027 on the recorder needs later ones.
