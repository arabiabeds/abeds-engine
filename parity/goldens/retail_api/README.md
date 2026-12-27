# retail API client goldens

What the Go service answers an agency about the bookings of the API client it is linked to, what it asks the suppliers
when the agency acts for that client, every row it leaves, and what it writes to the agency.

| File | Holds | Read by |
| --- | --- | --- |
| `bookings.jsonl.gz` | 1,000 made-up bookings with 4,491 steps: their pages, lists and sums, what cancelling costs, cancellations by the agency and by an operator, wishes to the hotel, and the agency's reports with these bookings in them | `tests/retail_api_bookings.rs` |
| `change.jsonl.gz` | 308 searches with 3,327 steps: a booking of the client is changed to a stay of the site, the hotel answers later or never, and the passes a server makes by itself end the change. 119 changes were made; the others were refused | the same |
| `clean.sql`, `rows.sql` | take out what both leave, and read what is left of one booking | recorder and test |
| `*.recorded_at` | when each was recorded: the test and its database live at this moment | the test |

A line of `bookings.jsonl.gz` is one booking in the form of [`../retail_cancel`](../retail_cancel/). A line of
`change.jsonl.gz` is one search in the form of [`../retail_bookings`](../retail_bookings/), whose recorder makes it.
Their readers are the same too.

Agency 9000001 is linked to the client `key-free` of the clone, whose key is live, and agency 9000010 to one with a test
key. Now and then the client is suspended, has no key or another one, or is linked to an agency below: then nobody may
learn that there are such bookings.

Three things differ on purpose, and the reader knows them. A room of a booking that has nothing left to cancel gets 409
with the reason, where the Go service answers 500. A text that is no JSON at all is refused before anybody asks who may
do that. And a report names the first day when both are unreadable, where the Go service names one of them by chance: no
request here has two.

What the recordings cannot show is in `tests/retail_bookings_alone.rs`: an agent who closes the page, and a booking that
is itself what the client waits for. The vouchers are in [`../retail_documents`](../retail_documents/).

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/). The stays lie in June 2027: from
May 2027 on the recorder needs later ones.
