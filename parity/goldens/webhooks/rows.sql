-- Everything a request about webhooks can leave behind. The secrets are new each time: shown is that there
-- is one, and whether it has the length of a sealed one.
SELECT jsonb_build_object(
    'subscriptions', (SELECT jsonb_agg(to_jsonb(s) - ARRAY['secret_ciphertext', 'secret_nonce']
            || jsonb_build_object('secret', length(s.secret_ciphertext), 'nonce', length(s.secret_nonce)) ORDER BY client_id)
        FROM own_portal.partner_webhook_subscriptions s),
    'deliveries', (SELECT jsonb_agg(to_jsonb(d) ORDER BY id) FROM own_portal.partner_webhook_deliveries d),
    'notifications', (SELECT jsonb_agg(to_jsonb(n) ORDER BY notification_id)
        FROM own_portal.push_notifications n WHERE notification_id LIKE 'sim_%'),
    'messages', (SELECT jsonb_agg(to_jsonb(m) ORDER BY itinerary_id, created_at)
        FROM own_portal.property_messages m WHERE itinerary_id LIKE '10888%' OR itinerary_id LIKE 'TEST-%'),
    'bookings', (SELECT jsonb_agg(jsonb_build_object('id', booking_id, 'status', status, 'hcn', hcn, 'updated_at', updated_at,
            'cancel_refund_amount', cancel_refund_amount) ORDER BY booking_id)
        FROM own_portal.bookings WHERE booking_id LIKE 'ABD-BKG-PARITY%'),
    'lines', (SELECT jsonb_agg(to_jsonb(l) - 'id' ORDER BY booking_id, line_number)
        FROM own_portal.booking_lines l WHERE booking_id LIKE 'ABD-BKG-PARITY%')
)::text
