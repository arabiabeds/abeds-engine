-- Everything the creates of one client left in the tables. Ids, keys and moments are new each time: the
-- readers mask those that are left here.
WITH hold AS (
    SELECT * FROM own_portal.live_offer_holds WHERE client_id = $1
), booking AS (
    SELECT * FROM own_portal.bookings WHERE client_id = $1
), line AS (
    SELECT l.*, row_number() OVER (ORDER BY l.id) AS place, b.create_hold_id
    FROM own_portal.booking_lines l JOIN booking b USING (booking_id)
)
SELECT jsonb_build_object(
    'holds', (SELECT jsonb_agg(jsonb_build_object('claimed', claimed_at IS NOT NULL, 'consumed', consumed_at IS NOT NULL) ORDER BY id)
        FROM hold),
    'bookings', (SELECT jsonb_agg(to_jsonb(b)
            - ARRAY['created_at', 'updated_at', 'failed_at', 'create_hold_id', 'create_unknown_at',
                    'supplier_check_next_at', 'create_credit_reservation_id']
            || jsonb_build_object('hold', h.place, 'failed', failed_at IS NOT NULL, 'unknown', create_unknown_at IS NOT NULL,
                'is_looked_up', supplier_check_next_at IS NOT NULL,
                'looked_up_after', round(extract(epoch FROM supplier_check_next_at - create_unknown_at)),
                'reserved', create_credit_reservation_id IS NOT NULL) ORDER BY h.place)
        FROM booking b LEFT JOIN (SELECT id, row_number() OVER (ORDER BY id) AS place FROM hold) h ON h.id = b.create_hold_id),
    'lines', (SELECT jsonb_agg(to_jsonb(l)
            - ARRAY['id', 'created_at', 'updated_at', 'supplier_reference_context', 'place', 'create_hold_id'] ORDER BY l.id)
        FROM line l),
    'attempts', (SELECT jsonb_agg(to_jsonb(a) - ARRAY['id', 'hold_id', 'created_at'] ORDER BY a.hold_id, a.operation, a.id)
        FROM own_portal.commerce_attempts a JOIN hold h ON a.hold_id = h.id),
    'disputes', (SELECT jsonb_agg(to_jsonb(d) - ARRAY['id', 'booking_line_id', 'created_at', 'updated_at', 'sf_next_attempt_at']
            || jsonb_build_object('line', l.place) ORDER BY d.id)
        FROM own_portal.price_disputes d JOIN booking b USING (booking_id) LEFT JOIN line l ON l.id = d.booking_line_id),
    'incidents', (SELECT jsonb_agg(to_jsonb(i) - ARRAY['id', 'created_at', 'sf_next_attempt_at', 'hold_id']
            || jsonb_build_object('of_its_hold', i.hold_id = b.create_hold_id) ORDER BY i.id)
        FROM own_portal.supplier_booking_incidents i JOIN booking b USING (booking_id)),
    'events', (SELECT jsonb_agg(to_jsonb(e) - ARRAY['id', 'created_at', 'next_attempt_at'] ORDER BY e.id)
        FROM own_portal.partner_webhook_deliveries e WHERE e.client_id = $1),
    'reservations', (SELECT jsonb_agg(r.amount_usd ORDER BY r.id)
        FROM own_portal.client_credit_reservations r JOIN own_portal.clients c ON c.id = r.client_id WHERE c.api_key = $1)
)::text,
(SELECT coalesce(string_agg(encode(supplier_reference_context, 'hex'), ',' ORDER BY place), '') FROM line)
