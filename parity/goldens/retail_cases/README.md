# retail cases goldens

What agencies bring to our staff, as the Go service does it: disputes about bookings, questions to the assistant, support
tickets, and how all of that becomes Cases in Salesforce.

| File | Holds | Read by |
| --- | --- | --- |
| `disputes.jsonl.gz` | 1,759 requests about disputes, with the answers and what the journal and the tables hold | `tests/retail_cases.rs` |
| `support.jsonl.gz` | 1,535 requests to the assistant and about tickets, with what the model was told | `tests/retail_cases.rs` |
| `cases.jsonl.gz` | 60 rounds with 1,069 requests to Salesforce, 95 of which fail, about 68 disputes and 66 tickets | `tests/retail_cases.rs` |
| `setup.sql` | twelve bookings in every status there is, and where the ids begin | recorder and test |
| `rows.sql` | reads what is known here of the Cases | recorder and test |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

The agencies are those of [`../retail_cancel`](../retail_cancel/). Both services give the same ids, so the requests hold
them as they are. Statements before a step play our staff, or let an hour go by.

Nothing leaves the machine. The model says what the recorder tells it to: it uses tools, asks for some that do not exist,
proposes to pay, wraps its JSON in words, and fails. The test compares what the model was told, word for word. The made-up
Salesforce refuses one request in twelve, sometimes after it has done what was asked, while our staff works on the Cases.
The test compares each round without the order of its requests, because only the outcome of a round counts.

What differs on purpose is not recorded, and has tests of its own: two people who raise the same dispute at the same
moment, and a comment that is longer than Salesforce takes.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
