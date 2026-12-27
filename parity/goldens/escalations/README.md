# escalations goldens

What our operations have to settle with suppliers, as the Go service brings it to them in Salesforce: bookings that a
supplier has, or can have, and that the client does not want, and suppliers that charge more than they had confirmed.

| File | Holds | Read by |
| --- | --- | --- |
| `rounds.jsonl.gz` | 60 rounds with 628 requests to Salesforce, 56 of which fail, about 46 incidents and 52 price disputes | `tests/escalations.rs` |
| `setup.sql` | the two made-up suppliers | recorder and test |
| `rows.sql` | reads what is known here of the Cases | recorder and test |

Each line is a round: statements that come before it (new bookings, hours that go by, a booking that reaches Salesforce),
the requests with their answers, and what the tables hold afterwards. The made-up Salesforce refuses one request in
twelve, sometimes after it has done what was asked, so the next round has to find the Case. The test compares each round
without the order of its requests, because only the outcome of a round counts.

The recorder works in a database of its own, `abeds_recording`: a copy of a small test database, dropped afterwards. The
test runs in a transaction of the test database and needs no clone.

What differs on purpose is not recorded, and has tests of its own: the name of a supplier is the one that our operators
gave it, and what our key became at a supplier is asked of its connection. The recording has suppliers whose name is their
code and no connection, so that both services say the same.

Record it with `record.sh <copy of the Go repository>`.
