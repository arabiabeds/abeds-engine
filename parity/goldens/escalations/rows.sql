-- What is known here of the Cases after a round, with the minutes until the next try. Of an error only that there was one.
SELECT json_build_object(
    'incidents', (SELECT coalesce(json_agg(json_build_array(booking_id, sf_case_id, sf_case_number, sf_attempts,
            sf_last_error IS NOT NULL, synced_at IS NOT NULL, sf_claimed_until IS NULL,
            CASE WHEN sf_case_id IS NULL THEN round(extract(epoch FROM sf_next_attempt_at - now()) / 60) END)
            ORDER BY booking_id), '[]')
        FROM own_portal.supplier_booking_incidents WHERE booking_id LIKE 'made-up-%'),
    'price_disputes', (SELECT coalesce(json_agg(json_build_array(id, sf_state, sf_case_id, sf_case_number, sf_dispute_id,
            sf_attempts, sf_last_error IS NOT NULL, sf_synced_at IS NOT NULL, sf_claimed_until IS NULL,
            CASE WHEN sf_state IN ('pending', 'case_open')
                THEN round(extract(epoch FROM sf_next_attempt_at - now()) / 60) END) ORDER BY id), '[]')
        FROM own_portal.price_disputes WHERE booking_id LIKE 'made-up-%'))::text
