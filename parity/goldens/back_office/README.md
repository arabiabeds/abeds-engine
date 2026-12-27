# What our staff does in the back office

Operators of the organizations of `../operator` look after the bookings of everybody.

`bookings.jsonl.gz` has 2,600 requests about 200 made-up bookings: those of agencies, of clients of the partner API and of
the portal itself, in every status there is. Their hotel numbers are written, their lines replaced, added and cancelled.
Rooms that a supplier may or may not have cancelled are settled, and so are wishes, prices in dispute and pushes. Every
e-mail to a supplier or an agency is in it.

The rows of a booking come with the first request about it, as SQL. Each request comes with its answer and with the rows it
changed. At most one thing is wrong with a request, because the two services need not look at its mistakes in the same
order.

| File | What it is |
|---|---|
| `setup.sql` | who is written to, after `../operator/setup.sql` and `../operator/suppliers.sql` |
| `rows.sql` | what is compared after every request |
| `record.sh <copy of the Go repository>` | records again, on the clone in the test container only |

The numbers of the first page are not recorded, because they count the real bookings of the clone too. The recorder stops
when an answer has a booking that is not made up.

`tests/back_office.rs` compares. These differences are meant:

- Go fails when a line is replaced that does not stand any more. We say so with 409.
- A replacing line is for as many rooms as the old one, and Go always writes one. The lines here are for one room, and a
  test of its own has one for two.
- Go shows the rates of a new line with more digits than the table keeps.
- Go writes a hotel number over any line, whatever booking the address names. We answer 404.
- A line with the number zero or less is a mistake in the address (400). Go looks for it and answers 404.
- Settling with an agency that has everything back already moves `updated_at` of its booking, because we claim the booking
  before we look.
- What does not fit into its column is a mistake of the caller. Go fails on it, so none is in the recording.
