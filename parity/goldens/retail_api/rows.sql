-- What is left of one booking of a client, by its itinerary: the booking with its lines and rooms, what the hotel was
-- asked for, the changes it takes part in, what our operations have to settle, and what the client is told. The readers
-- mask what is new each time.
WITH booking AS (
    SELECT * FROM own_portal.bookings WHERE itinerary_id = $1::bigint::text
)
SELECT jsonb_build_object(
    'booking', (SELECT to_jsonb(b) - 'updated_at' FROM booking b),
    'lines', (SELECT jsonb_agg(jsonb_build_object('status', l.status, 'refund', l.supplier_refund,
            'currency', l.supplier_refund_currency, 'is_claimed', l.cancellation_claim_id IS NOT NULL) ORDER BY l.line_number)
        FROM own_portal.booking_lines l JOIN booking USING (booking_id)),
    'rooms', (SELECT jsonb_agg(to_jsonb(r) - ARRAY['id', 'line_id', 'claim_id', 'session_id'] ORDER BY r.id)
        FROM own_portal.booking_room_cancellations r JOIN booking USING (booking_id)),
    'requests', (SELECT jsonb_agg(to_jsonb(r) - 'session_id' ORDER BY r.created_at)
        FROM own_portal.booking_change_requests r JOIN booking USING (itinerary_id)),
    'changes', (SELECT jsonb_agg(to_jsonb(c) - ARRAY['change_id', 'session_id'] ORDER BY c.created_at)
        FROM own_portal.booking_changes c JOIN booking b ON b.itinerary_id IN (c.old_itinerary_id, c.new_itinerary_id)),
    'incidents', (SELECT jsonb_agg(to_jsonb(i) - ARRAY['id', 'created_at', 'sf_next_attempt_at', 'hold_id'] ORDER BY i.id)
        FROM own_portal.supplier_booking_incidents i JOIN booking USING (booking_id)),
    'events', (SELECT jsonb_agg(to_jsonb(e) - ARRAY['id', 'created_at', 'next_attempt_at', 'event_id']
            #- '{payload,event_id}' #- '{payload,created_at}' ORDER BY e.id)
        FROM own_portal.partner_webhook_deliveries e WHERE e.client_id LIKE 'key-%' AND e.itinerary_id = $1::bigint::text)
)::text
