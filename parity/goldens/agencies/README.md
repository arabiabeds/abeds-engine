# agencies goldens

What the Go service answers on the API of the retail site, and what it leaves in the tables: signing in, the
signed-in user, agencies, their users, credit, ledger, payments, commissions and logos.

| File | Holds | Read by |
| --- | --- | --- |
| `agencies.jsonl.gz` | 1,587 requests | `tests/retail_agencies.rs` |
| `rows.sql` | the rows of the made-up agencies, one line each | the recorder and the test |
| `clean.sql` | takes them out again and sets the counters of the ids | the recorder and the test, also `tests/retail_alone.rs` |

The first line has the moment of the recording, the exchange rates and the SQL that writes thirteen agencies: a tree
four levels deep, one with a suspended agency in the middle, and roots that share their limit with an API client in
every way there is. All their ids are above 9,000,000 and every name and address is made up.

Every other line is one request on top of all before it: whose session it has, the answer, and the rows that are not
what they were. A line whose request starts with `SQL` is a change from outside, which lets back in whoever the
requests before it have shut out. `reloads` says how often the supplier rules were read again.

The test does not compare what differs from run to run (moments, password hashes, the signature of a session), nor
what a library says about a damaged document. A PNG is compared by its pixels. It knows five requests that we answer
and Go does not, such as a page before the first one of a list, or a slash too many at the end of an address.

Where the site is served, how password guessing is slowed down and the rules that protect an agency from itself are in
`tests/retail.rs`. Changes at the same moment are in `tests/retail_alone.rs`.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
