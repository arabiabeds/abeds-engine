# The jobs that find what is the same

What the Go matching makes of the hotels, the rooms and the regions of the clone: first in a dry run, which only writes
down what it would do, and then for real.

| Folder | What the job does there |
|---|---|
| `hotels` | holds every supplier that has hotels against every other one |
| `rooms` | folds the rooms that one supplier lists several times, and then compares the suppliers inside every hotel |
| `destinations` | from the zones of Juniper to the regions of Expedia |

| File | What it is |
|---|---|
| `setup.sql` | what the clone has none of, such as photos, zones, rejected pairs, and rooms that nobody has folded yet |
| `sample.sql` | the hotels that the job looks at: the coast of the Red Sea, and a third of what HyperGuest sells. The other jobs look at everything |
| `decisions.jsonl.gz` | the file of the dry run, a line for every pair and for every group of rooms |
| `waiting.jsonl.gz` | what a later look at the hotels that wait already would write beside each pair |
| `rows.sql`, `rows.jsonl.gz` | what the real run has left in the queue, in the journal and in what it has merged |
| `counted.json` | what Go has counted in both runs. Nothing compares it: ours counts other things |

`record.sh <copy of the Go repository> hotels|rooms|destinations` records again. The real run merges for good, so it works
on a copy of the clone and drops it afterwards. `crates/mapping/tests/runs` compares. Ours works on the clone itself,
inside a transaction that is taken back.

The hotels of the whole catalogue take several minutes, and their recording is too large to keep:

```sh
./record.sh <copy of the Go repository> hotels /some/directory
HOTEL_RUN=/some/directory cargo test -p abeds-mapping --test runs -- --ignored
```

Where Go leaves an order to chance, the recorder makes it take the one that ours takes (`recorder/same-order.sh`):

- of counterparts that are equally near and equally named, the lowest ids;
- of two names that a supplier has for one and the same pair of rooms, the first.

In a dry run Go only counts what the folds of the rooms would do. The recorder writes a line for every group and for every
pair, as ours does.

What the two do differently on purpose does not show in the recordings:

- Go merges a pair even when an operator has rejected it since the run read the queue.
- Go goes over the legs with left-over pairs again only when the sweep has merged something. When it was the queue that
  merged one of the two hotels, the pair waits for the next run.
- `-match-retire-unrefreshed` takes every waiting pair out of the queue that the run has not found, also those of suppliers
  that it did not look at.
- Two pairs that lead each other by nothing at all count as the best of the other hotel in Go's dry run file.
- Go's room matching is over when none of the hotels of a page has a room.
