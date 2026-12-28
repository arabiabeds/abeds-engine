# booking

Quote, hold, book and everything after the sale.

- The hold is the authority: price, currency, refundability and dates come from it.
- Every attempt is a row before the supplier is called. Nothing is cancelled automatically.
- Work after a supplier call finishes even if the client disconnects.
- We refund by our stored policy; the supplier's refund is stored beside it and may be unknown.
- Partner events are written in the same transaction as the booking header.
