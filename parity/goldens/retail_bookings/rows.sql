-- What one booking of an agency left in the tables: its row, the ledger of the whole chain, and the platform's booking
-- with its hold. The readers mask what is new each time.
SELECT jsonb_build_object(
    'booking', (SELECT to_jsonb(r) - ARRAY['created_at', 'updated_at'] FROM own_portal.retail_bookings r WHERE r.id = $1),
    'ledger', (SELECT jsonb_agg(to_jsonb(l) - ARRAY['id', 'created_at'] ORDER BY l.id)
        FROM own_portal.retail_ledger l WHERE l.booking_id = $1),
    'platform', (SELECT jsonb_agg(to_jsonb(b)
            - ARRAY['created_at', 'updated_at', 'failed_at', 'create_hold_id', 'create_unknown_at',
                    'supplier_check_next_at', 'create_credit_reservation_id']
            || jsonb_build_object('hold_total', h.total_amount, 'was_charged', create_credit_reservation_id IS NOT NULL,
                'lines', (SELECT jsonb_agg(jsonb_build_array(l.supplier_amount, l.cost_currency, l.price_change) ORDER BY l.id)
                    FROM own_portal.booking_lines l WHERE l.booking_id = b.booking_id)))
        FROM own_portal.bookings b LEFT JOIN own_portal.live_offer_holds h ON h.id = b.create_hold_id
        WHERE b.client_reference = 'retail-' || $1::bigint OR b.itinerary_id =
            (SELECT itinerary_id FROM own_portal.retail_bookings WHERE id = $1)),
    'disputes', (SELECT jsonb_agg(to_jsonb(d) - ARRAY['id', 'booking_line_id', 'created_at', 'updated_at', 'sf_next_attempt_at'] ORDER BY d.id)
        FROM own_portal.price_disputes d JOIN own_portal.bookings b USING (booking_id)
        WHERE b.client_reference = 'retail-' || $1::bigint)
)::text
