# retail

The booking product for travel agencies. So far it has the agencies themselves (who they are, their users, credit,
ledger, payments, commissions and logos), their search, their offers to customers, and their bookings on credit or by
card with their changes, cancellation, papers and e-mails.

- **The tree.** An agency can have agencies below it. It reaches itself and those below; anything else does not exist
  for it.
- **The ledger** is only ever added to, at every level of the tree. A mistake is corrected with another row. All rows of
  an agency are in its credit currency, because what it owes is their sum.
- **Credit** is handed down: a limit cannot be above the one of the agency above. A root can share its limit with an API
  client (`own_portal.client_retail_links`) and then sees the client's.
- **What the agency above earns** on an agency is hidden from it.

- **A price** goes down the tree: our own markup at the root, then what every agency earns on the one below it. It is
  rounded up to a whole amount per night, because an agency never sees cents. The markup an agent types in for a customer
  comes on top of that.
- **A search** is one search of the platform. What it found is kept without prices for half an hour in this process, and
  is priced for whoever reads it: `src/search.rs`. The answers are compared with the Go service in
  `parity/goldens/retail_view` and `parity/goldens/retail_search`.
- **A quote** is the supplier's confirmed price in the agency's terms. It stays in this process and is good for one
  booking by the user who asked for it: `src/quote.rs`. The agency pays what it was shown. A dearer supplier costs us
  part of our markup, and above what the root agency pays us there is no quote and no booking.
- **A booking** first writes its own row and charges every level of the chain, and only then asks the supplier. It gives
  the money back when there is no booking, and keeps it while nobody knows: `src/bookings/create.rs` and
  `src/bookings/outcome.rs`. The platform finds our row, and we find the platform's, by the reference `retail-<id>`.
- **A cancellation** holds the booking, asks the platform, and gives every level of the chain back the part its own terms
  say: `src/bookings/cancel.rs`. The free time of an agency ends some hours before the supplier's, so that we are never
  charged for what it got for free. While nobody knows whether the supplier cancelled, the booking is under review.
- **A change** books the new stay first and cancels the old booking once the new one is confirmed:
  `src/bookings/change.rs`. A guest is never without a room, but the chain needs the credit for both for that time. A
  hotel that answers later, or a server that stops in between, leaves the rest to the pass.
- **An operator** cancels an agency's booking on the portal like any other. The partner API tells this crate, and the
  agency is refunded right after as if it had cancelled itself. What was missed is made up before the agency's own next
  cancellation.
- **A card** pays a booking instead of the agency's credit, alone or with up to three others: `src/payments.rs`. The
  money is held first, taken once the supplier has accepted, and given back in part or whole with a cancellation. What it
  pays takes away the charge of every level again. A server without a card provider reads the bookings that were paid by
  card, but neither settles nor cancels them, because their money moves with them.
- **A paper** is a voucher for the guest or a proforma for the agency: `src/documents.rs`. Both are drawn on a `Paper` in
  millimetres and only then become a PDF, with `krilla`, because the framework makes none. The texts are translated with
  `lang/tr.json`, whose keys are the English texts. The fonts are in the crate: a server has none of its own.
- **An e-mail** tells the agency what became of a booking, or that its credit runs low: `src/letters.rs`. It is a job of
  the framework's queue that starts once the news is written down, reads the booking again and notes in
  `own_portal.retail_notifications` whether it left. With `QUEUE_CONNECTION=sync` the jobs run in this process and end
  with it. Papers and e-mails have their words in common: `src/wording.rs`.
- **A report** is the bookings and the money of a period for every agency of the tree, and who owes whom:
  `src/reports.rs`. The database adds up, so a long period takes no memory here. The same bookings, the list of bookings
  and a ledger can be saved as CSV or as a workbook. A file of more than 20,000 rows is refused, because one that ends
  early looks complete.
- **An API client** can be linked to a root agency. The agency then sees that client's own bookings beside its own, and
  can cancel them, whole or by room, ask the hotel for something, and move one to a stay it books here:
  `src/api_bookings.rs`. They are the platform's rows and never copied. The agency acts as the client, so the client's
  terms and credit count, and our records name the person. Whoever may not see them reads that they do not exist.
- **An offer** is what an agent hands to a customer before anything is booked: rates of a search, each with the agent's
  commission and markup on top, as a PDF or an e-mail: `src/offers.rs`. It holds no room and no price, and nothing is
  booked from it. The photos of its hotels are downloaded for each paper.
- **A dispute** is what an agency complains about to us, one booking at a time, with comments and files: `src/disputes.rs`.
  Whoever sees the booking sees it. Our staff answers in Salesforce and never here.
- **Help** is an assistant and tickets for our staff, for one user and nobody else of the agency: `src/support.rs`. The
  assistant is a language model behind our own AI gateway (`AI_API_URL`). It only reads, as the user, and what it
  proposes is a button that goes the usual way. Without a gateway there are only the tickets.
- **A Case** is what a dispute or a ticket becomes in Salesforce: `src/cases.rs`. Every three minutes one round opens the
  missing ones, tells them the comments and files, and brings back the status and what our staff published. The rows are
  the queue, so nothing is lost while Salesforce is away. Only one service may do it (`RETAIL_CASES=on`), or our staff
  reads every comment twice.
- **Who sees a booking**: the agency, and those above it. Each sees the prices from its own level down.

Quotes and bookings are compared with the Go service in `parity/goldens/retail_bookings`, changes in
`parity/goldens/retail_change`, cancellations in `parity/goldens/retail_cancel`, card payments in
`parity/goldens/retail_cards`, papers in `parity/goldens/retail_documents`, e-mails in `parity/goldens/retail_mail`,
reports in `parity/goldens/retail_reports`, the bookings of an API client in `parity/goldens/retail_api`, offers in `parity/goldens/retail_offers`, and disputes,
support and their Cases in `parity/goldens/retail_cases`.

A refusal is an `ApiError` inside the error, with its own status. The site's API is in the application:
`src/routes/retail.rs`, on the hosts of `RETAIL_HOST` and nowhere else.
