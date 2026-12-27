# Which hotels, rooms and destinations are the same

Operators decide about the pairs that the matching has found, take a hotel out of one it does not belong to, and upload
lists of pairs. They also see the jobs that find the pairs, and how far the mapping has come.

`requests.jsonl.gz` has 1,700 requests. Each comes with its answer and with the rows it changed. The queue holds only
pairs that are made up: hotels `H9…`, rooms `R9…` and destinations `parity-…` of four suppliers that do not exist. At most
one thing is wrong with a request, because the two services need not look at its mistakes in the same order.

| File | What it is |
|---|---|
| `setup.sql` | who may do it and the made-up mapping, after `../operator/setup.sql`; the clone's own queue is put aside |
| `rows.sql` | what is compared after every request |
| `counted.json` | how far the mapping of this world has come, as Go counts it |
| `record.sh <copy of the Go repository>` | records again, on the clone in the test container only |

`tests/mapping.rs` compares. What the two services do differently on purpose is left out of the recording and has tests of
its own there:

- Go takes every word but `accept` for a rejection, lets a later decision replace an earlier one, and says of a pair whose
  hotel has gone into a third one that it is accepted.
- When Go accepts everything, it stops at a page full of pairs that cannot be merged, and counts those once for every page.
  It also accepts pairs of which one side is gone, so the recorder takes those out of the queue first.
- Go judges the last hotel of a limited run by the rooms that the limit leaves of it, and fails on a supplier without a
  code.
- Go looks for the room of a list in every hotel, ignores what a line asks for, and passes over destinations. A list that
  cannot be merged is refused without the line that is at fault. `tests/desk/portal.rs` compares only that it is refused.
- "Ready to merge A into B" says nothing about which of the two stays. We say "with".
