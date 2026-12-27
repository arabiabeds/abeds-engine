-- Takes out what the recorder and the test of these recordings write. The clone has no other row in the
-- tables of webhooks, so the numbers of the deliveries can begin anew.
DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.partner_webhook_subscriptions WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.push_notifications WHERE notification_id LIKE 'parity_%' OR notification_id LIKE 'sim_%';
DELETE FROM own_portal.property_messages WHERE itinerary_id LIKE '10888%' OR itinerary_id LIKE 'TEST-%';
DELETE FROM own_portal.booking_lines WHERE booking_id LIKE 'ABD-BKG-PARITY%';
DELETE FROM own_portal.bookings WHERE booking_id LIKE 'ABD-BKG-PARITY%';
ALTER SEQUENCE own_portal.partner_webhook_deliveries_id_seq RESTART WITH 5000;
