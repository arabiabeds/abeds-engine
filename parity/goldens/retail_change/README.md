# retail change goldens

What the Go service answers when an agency moves a booking to another stay, what it asks the suppliers, and every row it
leaves of both bookings.

| File | Holds | Read by |
| --- | --- | --- |
| `change.jsonl.gz` | 302 cases with about 5,000 steps: a booking, the attempts to change it, the hotel's answer, the passes a server makes by itself, and cancellations in between | `tests/retail_change.rs` |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

Recorder, SQL and reader are those of [`../retail_bookings`](../retail_bookings/): every line is one search and what is
done with what it found. A step without a request is the pass that a server makes every few minutes. What the supplier
does when the old booking is cancelled is written in the state of the line itself, as in [`../cancel`](../cancel/).

A booking that takes part in a change that waits is not changed again here. The Go service allows that, and then the
guest has two bookings; ours refuses it. That, a change that breaks off in the middle, and what our operations are told
are in `tests/retail_bookings_alone.rs`.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/). The stays lie in June 2027: from
May 2027 on the recorder needs later ones.
