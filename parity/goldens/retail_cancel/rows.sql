-- What the cancellations of one booking of an agency left: its row, the ledger of the whole chain, the platform's booking
-- with its lines and rooms, and what is kept about operators. The readers mask what is new each time.
WITH ours AS (
    SELECT * FROM own_portal.retail_bookings WHERE id = $1
), platform AS (
    SELECT p.* FROM own_portal.bookings p JOIN ours USING (itinerary_id)
)
SELECT jsonb_build_object(
    'booking', (SELECT to_jsonb(ours) - ARRAY['created_at', 'updated_at'] FROM ours),
    'ledger', (SELECT jsonb_agg(to_jsonb(l) - ARRAY['id', 'created_at'] ORDER BY l.id)
        FROM own_portal.retail_ledger l WHERE l.booking_id = $1),
    'platform', (SELECT jsonb_build_object('status', p.status, 'total', p.total_amount, 'refund', p.cancel_refund_amount,
        'penalty', p.cancel_penalty_amount, 'rooms', p.rooms) FROM platform p),
    'lines', (SELECT jsonb_agg(jsonb_build_object('status', l.status, 'refund', l.supplier_refund,
            'currency', l.supplier_refund_currency, 'is_claimed', l.cancellation_claim_id IS NOT NULL) ORDER BY l.line_number)
        FROM own_portal.booking_lines l JOIN platform USING (booking_id)),
    'rooms', (SELECT jsonb_agg(to_jsonb(r) - ARRAY['id', 'line_id', 'claim_id', 'session_id'] ORDER BY r.id)
        FROM own_portal.booking_room_cancellations r JOIN platform USING (booking_id)),
    'operators', (SELECT jsonb_agg(to_jsonb(a) - ARRAY['id', 'created_at'] ORDER BY a.id)
        FROM own_portal.retail_operator_actions a WHERE a.retail_booking_id = $1)
)::text
