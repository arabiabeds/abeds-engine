-- Everything a pass of the follow-up left in the tables. Moments are counted in steps of five seconds from now:
-- the made-up rows are written so that they all lie on such a step.
WITH booking AS (SELECT * FROM own_portal.bookings WHERE booking_id LIKE 'ABD-BKG-PARITY%')
SELECT jsonb_build_object(
    'holds', (SELECT jsonb_agg(jsonb_build_object('claimed', claimed_at IS NOT NULL, 'consumed', consumed_at IS NOT NULL) ORDER BY token_hash)
        FROM own_portal.live_offer_holds WHERE client_id = 'parity'),
    'bookings', (SELECT jsonb_agg(to_jsonb(b)
            - ARRAY['created_at', 'updated_at', 'create_hold_id', 'create_unknown_at', 'supplier_check_next_at',
                    'failed_at', 'create_credit_reservation_id', 'request_session_id']
            || jsonb_build_object('is_touched', updated_at > now() - interval '30 seconds', 'has_failed', failed_at IS NOT NULL,
                'next_look', round(extract(epoch FROM supplier_check_next_at - now()) / 5) * 5,
                'reserves', create_credit_reservation_id IS NOT NULL) ORDER BY booking_id) FROM booking b),
    'lines', (SELECT jsonb_agg(to_jsonb(l)
            - ARRAY['id', 'created_at', 'updated_at', 'supplier_reference_context', 'cancellation_claim_id', 'cancellation_claimed_at']
            || jsonb_build_object('is_claimed', l.cancellation_claim_id IS NOT NULL,
                'state', length(l.supplier_reference_context)) ORDER BY l.booking_id, l.line_number)
        FROM own_portal.booking_lines l JOIN booking USING (booking_id)),
    'rooms', (SELECT jsonb_agg(to_jsonb(r) - ARRAY['id', 'line_id', 'claim_id', 'session_id', 'created_at', 'updated_at'] ORDER BY r.booking_id, r.room_index)
        FROM own_portal.booking_room_cancellations r JOIN booking USING (booking_id)),
    'attempts', (SELECT jsonb_agg(to_jsonb(a) - ARRAY['id', 'hold_id', 'created_at']
            || jsonb_build_object('has_hold', a.hold_id IS NOT NULL) ORDER BY a.booking_id, a.operation, a.id)
        FROM own_portal.commerce_attempts a JOIN booking USING (booking_id)),
    'incidents', (SELECT jsonb_agg(to_jsonb(i) - ARRAY['id', 'created_at', 'sf_next_attempt_at', 'hold_id']
            || jsonb_build_object('has_hold', i.hold_id IS NOT NULL) ORDER BY i.booking_id)
        FROM own_portal.supplier_booking_incidents i JOIN booking USING (booking_id)),
    'disputes', (SELECT jsonb_agg(jsonb_build_object('booking_id', d.booking_id, 'itinerary_id', d.itinerary_id, 'line', d.booking_line_id IS NOT NULL,
            'supplier_code', d.supplier_code, 'supplier_ref_id', d.supplier_ref_id, 'expected', d.expected_amount,
            'booked', d.booked_amount, 'currency', d.currency, 'status', d.status, 'notes', d.notes) ORDER BY d.booking_id)
        FROM own_portal.price_disputes d JOIN booking USING (booking_id)),
    'events', (SELECT jsonb_agg(to_jsonb(e) - ARRAY['id', 'event_id', 'created_at', 'next_attempt_at'] ORDER BY e.itinerary_id, e.id)
        FROM own_portal.partner_webhook_deliveries e WHERE e.client_id LIKE 'key-%'),
    'changes', (SELECT jsonb_agg(to_jsonb(c) - ARRAY['created_at', 'updated_at', 'completed_at']
            || jsonb_build_object('is_completed', completed_at IS NOT NULL, 'is_touched', updated_at > now() - interval '30 seconds') ORDER BY c.change_id)
        FROM own_portal.booking_changes c WHERE c.change_id LIKE 'PARITY-%'),
    'reservations', (SELECT count(*) FROM own_portal.client_credit_reservations WHERE amount_usd = 26.6712)
)::text
