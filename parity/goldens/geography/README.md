# What our staff corrects of the map and of the taxes

Operators give regions other names, centres and spellings, draw the outline of a destination, and say which of our tax
types the taxes of the suppliers are.

`requests.jsonl.gz` has 2,000 requests. Each comes with its answer and with the rows it changed. The regions,
destinations and suppliers that are changed are made up, and all of their ids begin with `parity-`. Lists also find
regions of the clone. At most one thing is wrong with a request, because the two services need not look at its mistakes
in the same order.

| File | What it is |
|---|---|
| `setup.sql` | who may do it, the made-up regions and the tax names, after `../operator/setup.sql` |
| `rows.sql` | what is compared after every request |
| `record.sh <copy of the Go repository>` | records again, on the clone in the test container only |

`tests/geography.rs` compares, and has tests of its own for what is meant to differ:

- What a decoder says about coordinates that are no numbers is compared without its words.
- Go fails on an outline with heights or with a coordinate system of its own. We leave both out.
- Another spelling of a region has up to 256 characters. Go counts bytes. The recorded ones that are too long are plain
  letters.
- A `geometry` of `null` is a missing one for us. Go says that it has no coordinates.
