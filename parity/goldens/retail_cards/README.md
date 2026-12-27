# retail card goldens

What the Go service answers when an agency pays by card, what it asks the card provider and the supplier, and every row
it leaves.

| File | Holds | Read by |
| --- | --- | --- |
| `cards.jsonl.gz` | 271 cases with 4,220 steps: payments on one card or several, the bookings made with them, the notices of the provider, cancellations, and the passes a server makes by itself | `tests/retail_cards.rs` |
| `cancels.jsonl.gz` | 1,400 bookings with 4,164 steps, most of them paid by card: what a cancellation would cost, cancellations by the agency and by operators, and the refunds on the cards | `tests/retail_cards.rs` |
| `agencies.sql` | the made-up agencies, with somebody of every role | the recorder and the test |
| `rows.sql` | what is left of one booking: its row, its payment with the cards, the ledger of the whole chain, the commission, and the platform's booking | the recorder and the test |
| `recorded_at` | when it was recorded: the tests and their database live at this moment | the tests |

No provider is reached. Both sides have the same made-up one, and `events` say what happens there before a step: a card
that is held, declined or asks for the holder, a charge that is refused or answered later, a refund that fails, a
notice. `cards` is what the provider was asked to do in the step, with the key that keeps it from doing it twice.

In `cards.jsonl.gz` every booking goes the whole way, from the search to the refund. In `cancels.jsonl.gz` the bookings
and their payments are written with SQL, so that there are cards which were refunded before, never charged, or charged
without anybody here knowing. Its recorder is the one of [`../retail_cancel`](../retail_cancel/), and so are its
agencies. A pending booking is on credit there, because its cards are only charged once it is confirmed.

The ids of bookings are part of the answers. The test of `cards.jsonl.gz` stops at the first case that differs, because
all ids after it would be others.

What a recording cannot show is in `tests/retail_payments.rs` and `tests/retail_bookings_alone.rs`: an agent who closes
the page, a server that stops in the middle, a payment nobody goes on with, and a refund that cannot be written.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/). The stays lie in June 2027: from
May 2027 on the recorder needs later ones.
