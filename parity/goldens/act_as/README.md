# An operator who acts for somebody else

Operators search for themselves, as a client and as an agency, and book what they find for the agency.

`cases.jsonl.gz` has 848 cases. One case is what one operator does after the other: a search, the same one again in
another order, one hotel of it, quotes and bookings, and what of that is refused. A step has its answer, what the
suppliers were asked, the rows of a booking that was made, what our journal says of it, and the e-mails. The sessions of
the log come at the end of a case. At most one thing is wrong with a request, because the two services need not look at its
mistakes in the same order.

Ids that are new each time are written by a name: `<search 0>`, `<quote 1>`, `<run 0>`, and an offer as the rate id of its
supplier.

The clients, agencies and operators are made up. The first case only lists them. Then `move.sql` puts them into the first
organization of the clone, because its suppliers belong to that one. Nobody lists clients or agencies after it.

| File | What it is |
|---|---|
| `setup.sql` | more clients and agencies after `../operator/setup.sql`, and which suppliers they have |
| `move.sql` | into the organization of the suppliers |
| `actions.sql` | what our journal says of a booking |
| `record.sh <copy of the Go repository>` | records again, on the clone in the test container only |

`tests/act_as.rs` compares, and has tests of its own for what the recording does not show:

- Go ignores the supplier filter of a program, although it names the supplier of every rate. We follow it.
- What an operator searched and quoted is there for nobody else, also not for the user whose booking it becomes.
