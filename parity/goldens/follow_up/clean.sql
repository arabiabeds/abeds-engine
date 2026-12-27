-- Takes out what the recorder and the test of these recordings write.
DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id LIKE 'key-%' OR client_id LIKE 'retail:%';
DELETE FROM own_portal.partner_webhook_subscriptions WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.booking_changes WHERE change_id LIKE 'PARITY-%';
DELETE FROM own_portal.price_disputes WHERE booking_id LIKE 'ABD-BKG-PARITY%';
DELETE FROM own_portal.supplier_booking_incidents WHERE booking_id LIKE 'ABD-BKG-PARITY%';
DELETE FROM own_portal.commerce_attempts WHERE booking_id LIKE 'ABD-BKG-PARITY%';
DELETE FROM own_portal.booking_room_cancellations WHERE booking_id LIKE 'ABD-BKG-PARITY%';
DELETE FROM own_portal.booking_lines WHERE booking_id LIKE 'ABD-BKG-PARITY%';
DELETE FROM own_portal.bookings WHERE booking_id LIKE 'ABD-BKG-PARITY%';
DELETE FROM own_portal.live_offer_holds WHERE client_id = 'parity';
DELETE FROM own_portal.client_credit_reservations WHERE amount_usd = 26.6712;
