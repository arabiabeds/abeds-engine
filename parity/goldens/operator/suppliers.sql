-- What the requests about suppliers find besides setup.sql. Their profiles and accounts are made by the first requests,
-- because credentials are sealed with a nonce that nobody can write down beforehand.
SELECT setval(pg_get_serial_sequence('own_portal.suppliers', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.supplier_adapter_profiles', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.supplier_accounts', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.supplier_access_rules', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.supplier_access_rule_events', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.supplier_credential_read_audit', 'id'), 9100000);
INSERT INTO own_portal.suppliers (id, organization_id, name, code, status, priority, capabilities, created_at, updated_at)
VALUES
    (9000001, 9000004, 'Parity Rapid', 'parity_rapid', 'active', 100, '{"guest_editing": true}', '2025-01-01Z', '2025-01-01Z'),
    (9000002, 9000004, 'parity Juniper', 'parity_juniper', 'active', 90, '{}', '2025-01-01Z', '2025-01-01Z'),
    (9000003, 9000004, 'Parity iOL', 'parity_iol', 'inactive', 100, NULL, '2025-01-01Z', '2025-01-01Z'),
    (9000004, 9000004, 'Parity without a code', NULL, 'active', 100, '{}', '2025-01-01Z', '2025-01-01Z'),
    (9000005, 9000004, 'Parity booked', 'parity_booked', 'active', 5, '{}', '2025-01-01Z', '2025-01-01Z'),
    (9000006, 9000001, 'Parity of the others', 'parity_others', 'active', 100, '{}', '2025-01-01Z', '2025-01-01Z'),
    (9000007, 9000004, 'Parity second Juniper', 'parity_second', 'active', 100, '{}', '2025-01-01Z', '2025-01-01Z');
UPDATE own_portal.bookings SET supplier_id = 9000005, supplier_code = 'parity_booked' WHERE booking_id IN ('PARITY-1', 'PARITY-2');
INSERT INTO own_portal.booking_lines (booking_id, line_number, supplier_id, supplier_code, status, is_active, cost,
        cost_currency, cost_usd, cost_to_usd_rate, cost_eur, cost_to_eur_rate, cost_sar, cost_to_sar_rate)
    SELECT booking_id, line, supplier_id, code, status, active, usd, 'USD', usd, 1, usd, 1, usd, 1
    FROM (VALUES ('PARITY-1', 1, 9000005, 'parity_booked', 'CONFIRMED', TRUE, 812.25),
        ('PARITY-1', 2, 9000005, 'parity_booked', 'CONFIRMED', FALSE, 99),
        ('PARITY-2', 1, 9000005, 'parity_booked', 'CANCELLED', TRUE, 440),
        ('PARITY-3', 1, NULL, 'parity_rapid', 'CONFIRMED', TRUE, 100.5)
        ) AS lines (booking_id, line, supplier_id, code, status, active, usd);
INSERT INTO own_portal.supplier_access_rules (organization_id, client_id, supplier_codes, created_by, updated_by, updated_at)
VALUES (9000004, 9000004, '{}', 'setup', 'setup', '2025-01-01Z'),
    (9000004, 9000005, '{parity_booked,parity_rapid}', 'setup', 'setup', '2025-01-01Z');
