-- What a booking that was paid by card left: its row, the ledger of the whole chain, what we owe the agency, the payment
-- with its cards, and where the platform's booking stands. The readers mask what is new each time.
SELECT jsonb_build_object(
    'booking', (SELECT to_jsonb(r) - ARRAY['created_at', 'updated_at'] FROM own_portal.retail_bookings r WHERE r.id = $1),
    -- Go writes the reversals of a booking in any order.
    'ledger', (SELECT jsonb_agg(to_jsonb(l) - ARRAY['id', 'created_at']
            ORDER BY l.kind = 'booking_reversal', CASE l.kind WHEN 'booking_reversal' THEN l.agency_id * 2 + (l.amount > 0)::int END, l.id)
        FROM own_portal.retail_ledger l WHERE l.booking_id = $1),
    'commission', (SELECT jsonb_agg(to_jsonb(p) - ARRAY['id', 'created_at', 'updated_at'])
        FROM own_portal.retail_commissions_payable p WHERE p.booking_id = $1),
    'payment', (SELECT to_jsonb(s) - ARRAY['quote_id', 'created_at', 'updated_at']
        FROM own_portal.retail_payment_sessions s JOIN own_portal.retail_bookings r ON r.payment_session_id = s.id
        WHERE r.id = $1),
    'cards', (SELECT jsonb_agg(to_jsonb(c) - ARRAY['id', 'created_at', 'updated_at'] ORDER BY c.seq)
        FROM own_portal.retail_payment_parts c JOIN own_portal.retail_bookings r ON r.payment_session_id = c.session_id
        WHERE r.id = $1),
    'platform', (SELECT b.status FROM own_portal.bookings b JOIN own_portal.retail_bookings r USING (itinerary_id)
        WHERE r.id = $1),
    'operators', (SELECT jsonb_agg(to_jsonb(a) - ARRAY['id', 'created_at'] ORDER BY a.id)
        FROM own_portal.retail_operator_actions a WHERE a.retail_booking_id = $1)
)::text
