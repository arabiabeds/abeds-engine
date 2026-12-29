-- Takes the made-up people out with everything they booked at the portal. What the agency booked goes with
-- ../goldens/retail_bookings/clean.sql, which comes before. A booking of the portal belongs to no client, but the price
-- that was held for it names who did it. The copy knows no tax name that nobody has mapped.
CREATE TEMP TABLE browsed AS
    SELECT h.id AS hold_id, b.booking_id FROM own_portal.live_offer_holds h
    LEFT JOIN own_portal.bookings b ON b.create_hold_id = h.id WHERE h.client_id LIKE 'portal:browser-%';
DELETE FROM own_portal.price_disputes WHERE booking_id IN (SELECT booking_id FROM browsed);
DELETE FROM own_portal.supplier_booking_incidents WHERE booking_id IN (SELECT booking_id FROM browsed);
DELETE FROM own_portal.commerce_attempts WHERE hold_id IN (SELECT hold_id FROM browsed)
    OR booking_id IN (SELECT booking_id FROM browsed);
DELETE FROM own_portal.bookings WHERE booking_id IN (SELECT booking_id FROM browsed);
DELETE FROM own_portal.live_offer_holds WHERE id IN (SELECT hold_id FROM browsed);
DROP TABLE browsed;
DELETE FROM own_portal.tax_unmapped;
DELETE FROM own_portal.organization_audit_events WHERE actor_id LIKE 'browser-%';
CREATE TEMP TABLE browsed AS SELECT id, api_key FROM own_portal.api_credentials WHERE created_by LIKE 'browser-%';
UPDATE own_portal.clients SET api_key = NULL WHERE api_key IN (SELECT api_key FROM browsed);
DELETE FROM own_portal.api_credential_events WHERE credential_id IN (SELECT id FROM browsed);
DELETE FROM own_portal.api_credentials WHERE id IN (SELECT id FROM browsed);
DROP TABLE browsed;
DELETE FROM own_portal.portal_users WHERE id >= 9000000;
