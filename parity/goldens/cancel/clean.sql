-- Takes out what the recorder and the test of these recordings write.
DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.partner_webhook_subscriptions WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.booking_changes WHERE change_id LIKE 'PARITY-%';
DELETE FROM own_portal.commerce_attempts WHERE booking_id LIKE 'ABD-BKG-PARITY%';
DELETE FROM own_portal.bookings WHERE booking_id LIKE 'ABD-BKG-PARITY%';
