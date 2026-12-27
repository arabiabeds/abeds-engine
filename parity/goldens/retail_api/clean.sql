-- Takes out what the bookings of the made-up clients left. The agencies themselves go with
-- ../retail_bookings/clean.sql, which has to run after this.
DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.partner_webhook_subscriptions WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.booking_change_requests;
DELETE FROM own_portal.booking_changes;
DELETE FROM own_portal.supplier_booking_incidents WHERE client_id LIKE 'key-%' OR client_id LIKE 'retail:agency:9______';
DELETE FROM own_portal.commerce_attempts WHERE booking_id IN (SELECT booking_id FROM own_portal.bookings WHERE client_id LIKE 'key-%');
DELETE FROM own_portal.booking_room_cancellations WHERE booking_id IN (SELECT booking_id FROM own_portal.bookings WHERE client_id LIKE 'key-%');
DELETE FROM own_portal.booking_lines WHERE booking_id IN (SELECT booking_id FROM own_portal.bookings WHERE client_id LIKE 'key-%');
DELETE FROM own_portal.bookings WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.client_retail_links WHERE agency_id >= 9000000;
DELETE FROM own_portal.clients WHERE id >= 9000000;
UPDATE own_portal.clients SET status = 'active', api_key = 'key-free' WHERE name = 'Free';
