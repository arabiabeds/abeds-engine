# Catalogue goldens

What the Go service's `internal/db` reads for a search: places, hotels, members, content, rooms, fx
rates, suppliers and supplier rules.

| File | Holds |
| --- | --- |
| `reads.jsonl.gz` | 2,884 calls with their arguments, the first rows of each answer, its length and a hash of all rows |
| `clone.sh`, `setup.sql` | The database both sides read: a clone of our own copy, plus rows the copy has none of |
| `tidy.sh` | Takes out the dead rows that the tests leave in the clone |
| `clock.sql` | A clock of the database that a test sets back to the day its answers were recorded on |
| `record.sh`, `recorder/` | Records the calls from a copy of the Go repository |

`crates/db/tests/catalogue.rs` makes the same calls on the same clone and compares every row in
order. Only hotel content is kept: `setup.sql` replaces the copied clients and supplier rules with
synthetic ones.

    ./clone.sh                              # abeds_catalogue, 1.4 GB in the test container, about 25 s
    ./record.sh <copy of the Go repository> # about a minute; only after clone.sh or a change here

    ./tidy.sh                               # before a round of all tests, and before recording: some seconds

The clone stays between runs. The tests change only the cut outlines in it, which are a cache, and add
and remove one destination of their own.
Record again after every new clone made from another copy: the ids and texts come from it.
