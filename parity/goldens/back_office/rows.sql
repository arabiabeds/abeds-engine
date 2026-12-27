-- What the back office can change, one line each: which row it is, and what stands in it.
SELECT 'booking ' || booking_id AS row, (to_jsonb(b) - 'booking_id')::text AS content
FROM own_portal.bookings b WHERE booking_id LIKE 'PARITY-%'
UNION ALL
SELECT 'line ' || id, (to_jsonb(l) - 'id')::text FROM own_portal.booking_lines l WHERE booking_id LIKE 'PARITY-%'
UNION ALL
SELECT 'room cancellation ' || id, (to_jsonb(c) - 'id')::text
FROM own_portal.booking_room_cancellations c WHERE booking_id LIKE 'PARITY-%'
UNION ALL
SELECT 'change ' || change_id, to_jsonb(c)::text FROM own_portal.booking_changes c WHERE change_id LIKE 'PARITY-%'
UNION ALL
SELECT 'request ' || change_request_id, to_jsonb(q)::text
FROM own_portal.booking_change_requests q WHERE change_request_id LIKE 'PARITY-%'
UNION ALL
SELECT 'dispute ' || id, (to_jsonb(d) - 'id')::text FROM own_portal.price_disputes d WHERE booking_id LIKE 'PARITY-%'
UNION ALL
SELECT 'delivery ' || id, (to_jsonb(d) - 'id')::text
FROM own_portal.partner_webhook_deliveries d WHERE client_id LIKE 'parity-%'
UNION ALL
SELECT 'retail booking ' || id, (to_jsonb(b) - 'id')::text FROM own_portal.retail_bookings b WHERE id >= 9200000
UNION ALL
SELECT 'ledger ' || id, (to_jsonb(l) - 'id')::text FROM own_portal.retail_ledger l WHERE booking_id >= 9200000
UNION ALL
SELECT 'action ' || id, (to_jsonb(a) - 'id')::text
FROM own_portal.retail_operator_actions a WHERE retail_booking_id >= 9200000
