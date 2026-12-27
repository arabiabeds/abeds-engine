-- Takes everything out that the synthetic keys booked, and gives them back their credit and no events. What
-- the portal booked belongs to no client, but its hold does.
DELETE FROM own_portal.partner_webhook_deliveries WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.partner_webhook_subscriptions WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.client_credit_reservations r USING own_portal.clients c
    WHERE c.id = r.client_id AND c.api_key LIKE 'key-%';
UPDATE own_portal.clients SET credit_limit_usd = NULL, status = 'active' WHERE api_key LIKE 'key-%';
DELETE FROM own_portal.price_disputes WHERE booking_id IN
    (SELECT b.booking_id FROM own_portal.bookings b LEFT JOIN own_portal.live_offer_holds h ON h.id = b.create_hold_id
     WHERE b.client_id LIKE 'key-%' OR h.client_id LIKE 'key-%');
DELETE FROM own_portal.supplier_booking_incidents WHERE client_id LIKE 'key-%';
DELETE FROM own_portal.commerce_attempts WHERE hold_id IN
    (SELECT id FROM own_portal.live_offer_holds WHERE client_id LIKE 'key-%');
DELETE FROM own_portal.booking_lines WHERE booking_id IN
    (SELECT b.booking_id FROM own_portal.bookings b LEFT JOIN own_portal.live_offer_holds h ON h.id = b.create_hold_id
     WHERE b.client_id LIKE 'key-%' OR h.client_id LIKE 'key-%');
DELETE FROM own_portal.bookings WHERE client_id LIKE 'key-%' OR create_hold_id IN
    (SELECT id FROM own_portal.live_offer_holds WHERE client_id LIKE 'key-%');
DELETE FROM own_portal.live_offer_holds WHERE client_id LIKE 'key-%';
