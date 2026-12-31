# The keys of partners

Operators of the organizations of `../operator` make, change, disable and enable the keys of the partner API and give
them new secrets.

`requests.jsonl.gz` has 1,400 requests. Each comes with its answer and with the rows it changed. A key and a secret are
new each time, so only their form is compared. A key that was just made gets the name `parity-made-<id>` before the
next request, which can then ask for it. The Go service reads all keys once before the first request, as it does when it
starts, so `in_force` in its answers means what it means in production.

| File | What it is |
|---|---|
| `setup.sql` | clients with and without keys, and keys of other kinds, after `../operator/setup.sql` |
| `rows.sql` | what is compared after every request |
| `record.sh <copy of the Go repository>` | records again, on the clone in the test container only |

`tests/partner_keys.rs` compares, and tests that a change counts at once. The import of `API_CLIENTS` is tested in
`tests/startup.rs`.
