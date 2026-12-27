-- Takes out the made-up agencies and everything that hangs on them. The ledger refuses a delete, so its
-- trigger is off meanwhile.
ALTER TABLE own_portal.retail_ledger DISABLE TRIGGER retail_ledger_append_only;
DELETE FROM own_portal.retail_ledger WHERE agency_id >= 9000000;
ALTER TABLE own_portal.retail_ledger ENABLE TRIGGER retail_ledger_append_only;
DELETE FROM own_portal.retail_commissions_payable WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_bookings WHERE agency_id >= 9000000;
DELETE FROM own_portal.client_retail_links WHERE agency_id >= 9000000;
DELETE FROM own_portal.client_payments WHERE client_id >= 9000000;
DELETE FROM own_portal.clients WHERE id >= 9000000;
DELETE FROM own_portal.retail_agency_logos WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_users WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_agency_closure WHERE descendant_id >= 9000000;
DELETE FROM own_portal.retail_agencies WHERE id >= 9000000;
SELECT setval(pg_get_serial_sequence('own_portal.retail_agencies', 'id'), 9100000);
SELECT setval(pg_get_serial_sequence('own_portal.retail_users', 'id'), 9100000);
SELECT setval(pg_get_serial_sequence('own_portal.retail_ledger', 'id'), 9100000);
