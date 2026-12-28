# retail search goldens

What the Go service answers when agents search on the retail site, and what it keeps in the session log.

| File | Holds | Read by |
| --- | --- | --- |
| `searches.jsonl.gz` | 233 searches in 509 steps: the finished search, its event stream, the pages of its hotels and rooms, destinations, and requests that are refused | `tests/retail_search.rs` |
| `clean.sql` | takes the made-up agencies out again and gives the retail settings back | the recorder and the test |
| `recorded_at` | when it was recorded: the test lives at this moment | the test |

The agencies and their users are made up: two trees with different suppliers and currencies, agencies with and without a
percentage of their own, and an accountant, who may not search. A step without a user is SQL that runs before the next one, such as another default markup.

The suppliers are the made-up ones of [`../search`](../search/). How many states a search goes through depends on the
clock, so the recorder hides all but the last. The test polls until a search is complete. What an open page is told in
between has a test of its own there.

Ids, content keys, revisions and times are masked. The first hotels of a list are recorded as they are and the others as
fingerprints. Two differences are known to the test: what a JSON parser says about a form it cannot read, and the order
of places with the same name and the same number of hotels, which is random in Go.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
