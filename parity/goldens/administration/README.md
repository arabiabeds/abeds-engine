# What our staff administers

Operators of the organizations of `../operator` look after the accounts of the portal, the tokens of programs and the
addresses that may load photos, and read the session log.

`requests.jsonl.gz` has 2,000 requests. Each comes with its answer and with the rows it changed. A password, a token and
the secret of a key are new each time, so only their form is compared. The sessions are those that the Go service has
written for `../sessionlog/store.json.gz`: both services open the same files. At most one thing is wrong with a request,
because the two services need not look at its mistakes in the same order.

| File | What it is |
|---|---|
| `setup.sql` | more accounts and tokens, the addresses and what they have loaded, after `../operator/setup.sql` |
| `rows.sql` | what is compared after every request |
| `record.sh <copy of the Go repository>` | records again, on the clone in the test container only |

A platform owner sees all platform owners, those of the clone too. `../catalogue/setup.sql` has taken their names away.

`tests/administration.rs` compares, and has tests of its own for what is meant to differ:

- Go fails on an account for an organization that does not exist. We say so with 400.
- We name the field that has the end of a token in the past.
- In the text of a session we write a value that is no text as JSON. Go writes `1.2e+06` and `map[…]`. The recorded
  sessions have none.
- Go counts a page before the first one as given. For us it is the first one, and the answer says 0.
