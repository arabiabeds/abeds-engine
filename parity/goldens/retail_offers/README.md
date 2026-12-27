# retail offers goldens

What agents offer to their customers before anything is booked, as the Go service does it: the offers and their lines,
what every user may see and change, the paper, and the e-mail with it.

| File | Holds | Read by |
| --- | --- | --- |
| `offers.jsonl.gz` | 306 offers from searches of made-up suppliers at real hotels: 4,506 requests with their answers, 315 papers on 358 sheets, and 162 e-mails with their rows in the journal | `tests/retail_offers.rs` |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

The first line of the file is SQL that both run once. Every other line is one offer of one agent: a search, an offer made
from it, what the agent adds, prices, prints, sends and deletes, and what others get who try the same. The last one is
filled until it holds no more. The agencies are those of [`../retail_cancel`](../retail_cancel/), and
[`../retail_bookings/clean.sql`](../retail_bookings/clean.sql) takes them out again with what they offered.

No photo is downloaded and no e-mail leaves. Which picture a hotel has follows from the sum of the bytes of its address,
in the recorder and in the test: some are small, one is upright, one is no picture at all and one is missing.

Rate ids are recorded as the supplier's names for them, and the ids of searches and the moments are left out. The Go
service adds a rate again that the offer has already, although it means not to. It compares the party as text with what
the database made of it, and that is never the same. The recorder never adds one twice, and a test of its own says what
happens here.

Papers are compared as those of [`../retail_documents`](../retail_documents/).

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
