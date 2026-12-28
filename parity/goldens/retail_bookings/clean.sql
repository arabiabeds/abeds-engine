-- Takes out the made-up agencies with everything they offered and booked, their logos too. The ledger refuses a delete,
-- so its trigger is off meanwhile. The numbers start over, so that both services give the same ids.
ALTER TABLE own_portal.retail_ledger DISABLE TRIGGER retail_ledger_append_only;
DELETE FROM own_portal.retail_ledger WHERE agency_id >= 9000000;
ALTER TABLE own_portal.retail_ledger ENABLE TRIGGER retail_ledger_append_only;
DELETE FROM own_portal.retail_commissions_payable WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_notifications WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_offers WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_operator_actions WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_disputes WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_support_tickets WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_support_conversations WHERE agency_id >= 9000000;
UPDATE own_portal.retail_payment_sessions SET booking_id = NULL WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_bookings WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_payment_sessions WHERE agency_id >= 9000000;
DELETE FROM own_portal.price_disputes WHERE booking_id IN
    (SELECT booking_id FROM own_portal.bookings WHERE client_id LIKE 'retail:agency:9______');
DELETE FROM own_portal.push_notifications WHERE itinerary_id IN
    (SELECT itinerary_id FROM own_portal.bookings WHERE client_id LIKE 'retail:agency:9______');
DELETE FROM own_portal.supplier_booking_incidents WHERE client_id LIKE 'retail:agency:9______';
DELETE FROM own_portal.commerce_attempts WHERE hold_id IN
    (SELECT id FROM own_portal.live_offer_holds WHERE client_id LIKE 'retail:agency:9______')
    OR booking_id IN (SELECT booking_id FROM own_portal.bookings WHERE client_id LIKE 'retail:agency:9______');
DELETE FROM own_portal.booking_lines WHERE booking_id IN
    (SELECT booking_id FROM own_portal.bookings WHERE client_id LIKE 'retail:agency:9______');
DELETE FROM own_portal.bookings WHERE client_id LIKE 'retail:agency:9______';
DELETE FROM own_portal.live_offer_holds WHERE client_id LIKE 'retail:agency:9______';
DELETE FROM own_portal.client_retail_links WHERE agency_id >= 9000000;
DELETE FROM own_portal.clients WHERE id >= 9000000;
DELETE FROM own_portal.retail_users WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_agency_closure WHERE descendant_id >= 9000000;
DELETE FROM own_portal.retail_agencies WHERE id >= 9000000;
SELECT setval(pg_get_serial_sequence('own_portal.retail_bookings', 'id'), 9100000);
SELECT setval(pg_get_serial_sequence('own_portal.retail_ledger', 'id'), 9100000);
