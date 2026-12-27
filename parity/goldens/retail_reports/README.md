# retail reports goldens

What the Go service answers to an accountant: the summary of a period, and the bookings and the ledger as files.

| File | Holds | Read by |
| --- | --- | --- |
| `reports.jsonl.gz` | 1,203 answers about 420 made-up bookings of four agencies: 189 summaries, 112 CSV files, 87 workbooks, and refusals | `tests/retail_reports.rs` |

The first line is the SQL that writes the bookings, and a later line that is a list is SQL that runs before the answers
after it. A CSV file is compared as it is. A workbook is compared cell by cell, because no two writers pack the same file.

The guests have names a spreadsheet could take for a formula, several bookings are made at the first and the last moment
of a day, and the last answers are of an agency that shares its credit limit with a client of the partner API. That
client has no bookings: the reports with those of a client are in [`../retail_api`](../retail_api/).

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/).
