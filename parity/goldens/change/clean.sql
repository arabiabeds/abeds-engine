-- Takes out what the recorder and the test of these recordings write, and gives the suppliers their
-- settings back. The clone has older holds and bookings of the portal, which stay.
UPDATE own_portal.supplier_adapter_profiles SET configuration = configuration - 'change_request_email' - 'change_request_online'
    WHERE configuration::text LIKE '%change_request_%';
DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.partner_webhook_subscriptions WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.booking_change_requests;
DELETE FROM own_portal.booking_changes;
CREATE TEMPORARY TABLE IF NOT EXISTS parity_holds (id bigint);
CREATE TEMPORARY TABLE IF NOT EXISTS parity_bookings (booking_id text);
TRUNCATE parity_holds, parity_bookings;
INSERT INTO parity_holds SELECT id FROM own_portal.live_offer_holds
    WHERE client_id LIKE 'key-%' OR client_id LIKE 'portal:%' AND created_at > now() - interval '3 hours';
INSERT INTO parity_bookings SELECT booking_id FROM own_portal.bookings
    WHERE booking_id LIKE 'ABD-BKG-PARITY%' OR client_id LIKE 'key-%' OR create_hold_id IN (SELECT id FROM parity_holds);
DELETE FROM own_portal.price_disputes WHERE booking_id IN (SELECT booking_id FROM parity_bookings);
DELETE FROM own_portal.supplier_booking_incidents WHERE booking_id IN (SELECT booking_id FROM parity_bookings);
DELETE FROM own_portal.commerce_attempts WHERE booking_id IN (SELECT booking_id FROM parity_bookings)
    OR hold_id IN (SELECT id FROM parity_holds);
DELETE FROM own_portal.booking_room_cancellations WHERE booking_id IN (SELECT booking_id FROM parity_bookings);
DELETE FROM own_portal.booking_lines WHERE booking_id IN (SELECT booking_id FROM parity_bookings);
DELETE FROM own_portal.bookings WHERE booking_id IN (SELECT booking_id FROM parity_bookings);
DELETE FROM own_portal.live_offer_holds WHERE id IN (SELECT id FROM parity_holds);
