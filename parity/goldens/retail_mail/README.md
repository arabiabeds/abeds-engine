# retail mail goldens

The e-mails the Go service sends to agencies, with what its journal `own_portal.retail_notifications` says about each.
Nothing leaves the machine: both services give their e-mails to a provider in the test, which refuses everything for
`bounce@parity.example`.

| File | Holds | Read by |
| --- | --- | --- |
| `mail.jsonl.gz` | 207 cases with 2,465 steps and 205 e-mails: bookings that are made, changed, answered by the hotel and refused, vouchers that are shared, and credit that runs low | `tests/retail_mail.rs` |
| `cancels.jsonl.gz` | 500 bookings with 1,516 steps and 309 e-mails: whole and partial cancellations, half of them paid by card | the same |
| `recorded_at` | when they were recorded: the test and its database live at this moment | the same |

The recorders are those of [`../retail_bookings`](../retail_bookings/) and [`../retail_cancel`](../retail_cancel/), which
write down the e-mails of a step when this folder's `recorder` gives them a provider. The other recordings are not
changed by that. The Go service sends in the background; for the recording it sends at once, so that every e-mail
belongs to the step that caused it. Our test waits for them instead.

What is compared is the recipients, subject, text, HTML, tag, the names of the attached files and the row of the journal.
What the voucher says is in [`../retail_documents`](../retail_documents/). The differences we want are in
`tests/desk/post.rs`: one word of the Turkish texts, spaces around an address, and an e-mail that only we send.

Record it with `record.sh` after every new clone of [`../catalogue`](../catalogue/). The stays lie in June 2027: from
May 2027 on the recorder needs later ones.
