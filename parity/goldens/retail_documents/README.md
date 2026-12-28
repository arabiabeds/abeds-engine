# retail documents goldens

The papers the Go service makes of an agency's booking: every line of text with its place, size and colour, the rules
between the parts, and where the logo stands.

| File | Holds | Read by |
| --- | --- | --- |
| `documents.jsonl.gz` | 350 made-up bookings at real hotels, with 1,163 vouchers and proformas on 1,569 sheets, uploaded invoices, and refusals. The last 90 bookings are those of an API client, for the agency that is linked to it | `tests/retail_documents.rs` |
| `clean.sql` | takes out what the papers need beside the bookings | recorder and test |
| `recorded_at` | when it was recorded: the test and its database live at this moment | the test |

A line of the file is one booking: the SQL that makes it, and the requests with their answers. The agencies are those of
[`../retail_cancel`](../retail_cancel/); their logo, language, contact and the tax percentage change from line to line.

The Go service writes its files with a library that can leave them uncompressed. The recorder reads the text back from
them. Our files are made by another library and look different inside, so the test compares the paper before it becomes a
file, in points and to the second decimal, which is as exact as the Go files are.

Three things differ on purpose, and the test knows the two that occur here: a confirmation number has no spaces around
it, and an amount of nothing is never "-0.00". The third is a row of a proforma that does not fit on a sheet any more:
here its amount moves to the next one together with its text. No line of the file has one.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
