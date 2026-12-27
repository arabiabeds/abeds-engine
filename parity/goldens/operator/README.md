# What our staff does over the portal

Operators of a made-up organization, its programs with internal tokens, a platform owner and people who may do nothing
of it work in the portal.

| Recording | What happens in it |
|---|---|
| `retail.jsonl.gz` | 2,275 requests: agencies are opened and changed, get users, payments and invoices, and the retail site its settings. After that everybody signs in and out, and chooses an organization. Every e-mail about an invoice is in it. |
| `clients.jsonl.gz` | 2,500 requests: clients of the partner API are opened, changed, paid for, linked to agencies, and suspended together with them. |
| `suppliers.jsonl.gz` | 3,005 requests: suppliers are opened, changed and removed, get terms, profiles, logins and accounts, and clients and agencies get rules about who may serve them. |

Each request comes with its answer, the headers that a page or a program reads, and the rows it changed. It is sent again
exactly as it stands there: both sides sign sessions with the same made-up secret, and the sessions of the recording last
until 2099.

| File | What it is |
|---|---|
| `setup.sql` | organizations, portal users, tokens, clients, disputes, and the ledger |
| `suppliers.sql` | the suppliers and their bookings, for the last recording and for `../back_office` |
| `rows.sql` | what is compared after every request |
| `clean.sql` | takes it all out, after `../retail_bookings/clean.sql` |
| `record.sh <copy of the Go repository>` | records again, on the clone in the test container only |

The agencies are those of `../retail_cancel`, the bookings those of `../retail_cases`. Both are moved to an organization of
their own, because the lists of the clone's organization show bookings of real guests. The recorder stops when an answer
of the retail routes has a row that is not made up.

`tests/operator.rs` compares. These differences are meant:

- What is said about a body that nobody can read has other words, and does not name a field.
- About the timeouts of the search stages we say all the rules in one sentence, and Go says the one that is broken.
- Go asks for the mailbox of an agency in no order, and also writes to an empty address. We do neither.
- The framework gives its form cookie to whoever asks for an address that nobody serves.
- A payment of less than half a cent is refused. Go notes the one of an agency as 0.00 and fails on the one of a client,
  so neither is in the recording. The same goes for a client's limit below zero.
- Go lists no payments for a client of another organization, where we say that there is no such client.
- Go writes the moments of a client as `2026-05-04T10:00:00+00`, without the minutes of the offset.
- Go builds the connection of a profile or an account as soon as it is written, and says in a list whether that worked.
  No supplier is reached from here, so `runtime` is empty. When the connection cannot be built, Go takes the row back and
  its id is lost, so the test gives one up too.
- A credential that is no text is refused. Go keeps it and can never read it again, so none is in the recording.
- Go fails on an active supplier without a code as soon as one of its profiles is enabled, or somebody asks for its
  accounts. We refuse the first and answer the second.
- The framework reads a body before anybody looks at the address, so a request with mistakes in both is told the other one.
