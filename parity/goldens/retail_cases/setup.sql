-- Bookings of the agencies of ../retail_cancel in every status there is, only to complain about: nothing was booked for
-- them. The numbers of what agencies bring to our staff start over, so that both services give the same ids.
INSERT INTO own_portal.retail_bookings (id, agency_id, user_id, status, itinerary_id, property_id, hotel_name, checkin,
        checkout, nights, adults, guest_first_name, guest_last_name, guest_email, currency, net_total, sale_total, chain,
        supplier_total, supplier_currency, refundability, payment_method)
    OVERRIDING SYSTEM VALUE
    SELECT 9000100 + n, agency, 9000000 + who, status, CASE WHEN status <> 'failed' THEN 'made-up-' || n END, 'made-up',
        'Hôtel "Çınar" <' || n || '>', DATE '2027-06-01' + n, DATE '2027-06-03' + n, 2, 2, 'Jane', 'Doe',
        'jane@guest.example', currency, 100 + n, 110 + n, '[]', 90 + n, 'USD', 'refundable', 'credit'
    FROM (VALUES (1, 9000001, 1, 'confirmed', 'USD'), (2, 9000001, 1, 'cancelled', 'EUR'),
        (3, 9000002, 2, 'confirmed', 'TRY'), (4, 9000002, 2, 'pending', 'TRY'), (5, 9000002, 2, 'failed', 'TRY'),
        (6, 9000002, 5, 'confirmed', 'TRY'), (7, 9000002, 5, 'cancelling', 'TRY'), (8, 9000003, 3, 'confirmed', 'SAR'),
        (9, 9000003, 3, 'cancelled', 'SAR'), (10, 9000010, 4, 'confirmed', 'EUR'), (11, 9000010, 4, 'failed', 'EUR'),
        (12, 9000002, 2, 'cancelled', 'TRY')) AS bookings (n, agency, who, status, currency);
SELECT setval(pg_get_serial_sequence('own_portal.retail_disputes', 'id'), 9000000),
    setval(pg_get_serial_sequence('own_portal.retail_dispute_messages', 'id'), 9000000),
    setval(pg_get_serial_sequence('own_portal.retail_dispute_attachments', 'id'), 9000000),
    setval(pg_get_serial_sequence('own_portal.retail_support_conversations', 'id'), 9000000),
    setval(pg_get_serial_sequence('own_portal.retail_support_messages', 'id'), 9000000),
    setval(pg_get_serial_sequence('own_portal.retail_support_tickets', 'id'), 9000000),
    setval(pg_get_serial_sequence('own_portal.retail_support_ticket_messages', 'id'), 9000000);
