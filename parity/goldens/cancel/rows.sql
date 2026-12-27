-- What the cancellations of one booking left in the tables. Ids and claims are new each time, so they are
-- shown by their place.
WITH booking AS (
    SELECT * FROM own_portal.bookings WHERE itinerary_id = $1
), line AS (
    SELECT l.* FROM own_portal.booking_lines l JOIN booking USING (booking_id)
), room AS (
    SELECT c.* FROM own_portal.booking_room_cancellations c JOIN booking USING (booking_id)
), claim AS (
    SELECT claim_id, row_number() OVER (ORDER BY min(id)) AS place FROM room GROUP BY claim_id
)
SELECT jsonb_build_object(
    'booking', (SELECT to_jsonb(b) - 'updated_at'
            || jsonb_build_object('is_touched', b.updated_at > now() - interval '1 minute') FROM booking b),
    'lines', (SELECT jsonb_agg(to_jsonb(l)
            - ARRAY['id', 'updated_at', 'supplier_reference_context', 'cancellation_claim_id', 'cancellation_claimed_at']
            || jsonb_build_object('is_touched', l.updated_at > now() - interval '1 minute',
                'claim', coalesce(c.place::text, CASE WHEN l.cancellation_claim_id IS NOT NULL THEN 'of the line' END),
                'is_claimed', l.cancellation_claimed_at IS NOT NULL) ORDER BY l.line_number)
        FROM line l LEFT JOIN claim c ON c.claim_id = l.cancellation_claim_id),
    'rooms', (SELECT jsonb_agg(to_jsonb(r) - ARRAY['id', 'line_id', 'claim_id', 'session_id']
            || jsonb_build_object('line', l.line_number, 'claim', c.place, 'has_session', r.session_id IS NOT NULL) ORDER BY r.id)
        FROM room r JOIN claim c USING (claim_id) JOIN line l ON l.id = r.line_id),
    'attempts', (SELECT jsonb_agg(to_jsonb(a) - ARRAY['id', 'created_at'] ORDER BY a.id)
        FROM own_portal.commerce_attempts a JOIN booking USING (booking_id)),
    'events', (SELECT jsonb_agg(to_jsonb(e) - ARRAY['id', 'created_at', 'next_attempt_at', 'event_id']
            #- '{payload,event_id}' #- '{payload,created_at}' ORDER BY e.id)
        FROM own_portal.partner_webhook_deliveries e WHERE e.client_id LIKE 'key-%')
)::text
