-- Everything the changes of one booking left in the tables: the old booking, the new ones and what ties them
-- together. Ids, keys and moments are new each time: the readers mask those that are left here.
WITH hold AS (
    SELECT * FROM own_portal.live_offer_holds
    WHERE client_id LIKE 'key-%' OR client_id LIKE 'portal:%' AND created_at > now() - interval '3 hours'
), booking AS (
    SELECT * FROM own_portal.bookings
    WHERE booking_id LIKE 'ABD-BKG-PARITY%' OR client_id LIKE 'key-%' OR create_hold_id IN (SELECT id FROM hold)
)
SELECT jsonb_build_object(
    'holds', (SELECT jsonb_agg(jsonb_build_object('claimed', claimed_at IS NOT NULL, 'consumed', consumed_at IS NOT NULL) ORDER BY id)
        FROM hold),
    'bookings', (SELECT jsonb_agg(to_jsonb(b)
            - ARRAY['created_at', 'updated_at', 'failed_at', 'create_hold_id', 'create_unknown_at',
                    'supplier_check_next_at', 'create_credit_reservation_id']
            || jsonb_build_object('hold', h.place, 'is_touched', b.updated_at > now() - interval '1 minute',
                'unknown', create_unknown_at IS NOT NULL) ORDER BY h.place NULLS FIRST, b.booking_id)
        FROM booking b LEFT JOIN (SELECT id, row_number() OVER (ORDER BY id) AS place FROM hold) h ON h.id = b.create_hold_id),
    'lines', (SELECT jsonb_agg(to_jsonb(l)
            - ARRAY['id', 'created_at', 'updated_at', 'supplier_reference_context', 'cancellation_claim_id', 'cancellation_claimed_at']
            || jsonb_build_object('is_claimed', l.cancellation_claim_id IS NOT NULL) ORDER BY l.id)
        FROM own_portal.booking_lines l JOIN booking USING (booking_id)),
    'rooms', (SELECT jsonb_agg(to_jsonb(r) - ARRAY['id', 'line_id', 'claim_id', 'session_id', 'created_at', 'updated_at'] ORDER BY r.id)
        FROM own_portal.booking_room_cancellations r JOIN booking USING (booking_id)),
    'attempts', (SELECT jsonb_agg(to_jsonb(a) - ARRAY['id', 'hold_id', 'created_at'] ORDER BY a.hold_id NULLS FIRST, a.operation, a.id)
        FROM own_portal.commerce_attempts a WHERE a.booking_id IN (SELECT booking_id FROM booking) OR a.hold_id IN (SELECT id FROM hold)),
    'incidents', (SELECT jsonb_agg(to_jsonb(i) - ARRAY['id', 'created_at', 'sf_next_attempt_at', 'hold_id']
            || jsonb_build_object('has_hold', i.hold_id IS NOT NULL) ORDER BY i.id)
        FROM own_portal.supplier_booking_incidents i JOIN booking USING (booking_id)),
    'events', (SELECT jsonb_agg(to_jsonb(e) - ARRAY['id', 'created_at', 'next_attempt_at'] ORDER BY e.id)
        FROM own_portal.partner_webhook_deliveries e WHERE e.client_id LIKE 'key-%'),
    'changes', (SELECT jsonb_agg(to_jsonb(c) - ARRAY['updated_at']
            || jsonb_build_object('is_touched', c.updated_at > now() - interval '1 minute') ORDER BY c.created_at)
        FROM own_portal.booking_changes c),
    'requests', (SELECT jsonb_agg(to_jsonb(r) - ARRAY['updated_at']
            || jsonb_build_object('is_touched', r.updated_at > now() - interval '1 minute') ORDER BY r.created_at)
        FROM own_portal.booking_change_requests r)
)::text
