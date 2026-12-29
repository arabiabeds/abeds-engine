-- Who works in the portal, and what they find there. The agencies are those of ../retail_cancel, the bookings those of
-- ../retail_cases, and one more of each belongs to another organization. The organization of the clone keeps out of it,
-- because its lists would bring real bookings into the recording. Everybody's password is "made-up-password".
CREATE TABLE parity.kept_retail_settings AS TABLE own_portal.retail_settings;
DELETE FROM own_portal.retail_settings WHERE key <> 'cancel_buffer_hours';
INSERT INTO own_portal.organizations (id, slug, name, active, default_currency) OVERRIDING SYSTEM VALUE VALUES
    (9000001, 'Parity-Other', 'Other <Organization> & Co', TRUE, 'EUR'),
    (9000002, 'parity-closed', 'Closed', FALSE, 'USD'),
    (9000003, 'parity-bare', 'Without modules', TRUE, 'USD'),
    (9000004, 'parity', 'Parity', TRUE, 'USD');
INSERT INTO own_portal.organization_modules (organization_id, module) VALUES
    (9000001, 'control_api'), (9000004, 'control_api'), (9000004, 'control_ui');
UPDATE own_portal.retail_agencies SET organization_id = 9000004 WHERE id >= 9000000;
INSERT INTO own_portal.portal_users (id, username, password_hash, role, organization_id, status) OVERRIDING SYSTEM VALUE
    SELECT 9000000 + n, username, 'pbkdf2-sha256$1000$bWFkZS11cCBzYWx0IDEyMw$APW0uU5xeVHBRAgRc4AOSbiKZS6WjMKxMtQEMS1p2uM',
        role, organization_id, status
    FROM (VALUES (1, 'parity-operator', 'operator', 9000004, 'active'), (2, 'parity-viewer', 'viewer', 9000004, 'active'),
        (3, 'parity-other', 'operator', 9000001, 'active'), (4, 'parity-bare', 'operator', 9000003, 'active'),
        (5, 'parity-owner', 'platform_owner', NULL, 'active'), (6, 'Parity-Dev', 'developer', 1, 'active'),
        (7, 'parity-gone', 'operator', 9000004, 'disabled')) AS users (n, username, role, organization_id, status);
INSERT INTO own_portal.internal_api_tokens (id, organization_id, display_name, token_hash, scopes, expires_at, revoked_at)
    OVERRIDING SYSTEM VALUE
    SELECT 9000000 + n, organization_id, name, sha256(convert_to('abeds_int_made-up-' || name, 'UTF8')), scopes::jsonb,
        expires_at::timestamptz, revoked_at::timestamptz
    FROM (VALUES (1, 9000004, 'reads', '["retail:read","clients:read","organization:read","adapters:read","suppliers:read"]', NULL, NULL),
        (2, 9000004, 'writes',
         '["retail:read","retail:write","clients:read","clients:write","organization:read","organization:manage",
           "adapters:read","suppliers:read","suppliers:write","supplier_credentials:read"]', '2099-01-01Z', NULL),
        (3, 9000004, 'searches', '["search:read"]', NULL, NULL),
        (4, 9000004, 'expired', '["retail:read","retail:write"]', '2025-01-01Z', NULL),
        (5, 9000004, 'revoked', '["retail:read","retail:write"]', NULL, '2025-01-01Z'),
        (6, 9000001, 'other', '["retail:read","retail:write","clients:read","clients:write"]', NULL, NULL),
        (7, 9000003, 'bare', '["retail:read","retail:write"]', NULL, NULL)
        ) AS tokens (n, organization_id, name, scopes, expires_at, revoked_at);
INSERT INTO own_portal.retail_agencies (id, organization_id, parent_id, name, default_language, default_currency, status,
        credit_currency, credit_limit, card_commission_mode, contact_email, country_code, created_by)
    OVERRIDING SYSTEM VALUE VALUES
    (9000020, 9000001, NULL, 'Root of the others', 'en', 'EUR', 'active', 'EUR', 500, 'invoice_refund',
     'others@parity.example', 'DE', 'setup'),
    (9000030, 9000004, NULL, 'Free root', 'en', 'USD', 'active', 'USD', 900, 'invoice_refund', NULL, 'AE', 'setup'),
    (9000031, 9000004, NULL, 'free root in advance', 'tr', 'TRY', 'active', 'USD', 100.5, 'invoice_refund', NULL, 'TR',
     'setup'),
    (9000032, 9000004, NULL, 'Suspended root', 'en', 'USD', 'suspended', 'USD', 0, 'invoice_refund', NULL, 'AE', 'setup');
UPDATE own_portal.retail_agencies SET contact_email = CASE id WHEN 9000001 THEN 'accounts@parity.example'
    WHEN 9000002 THEN 'bounce@parity.example' ELSE '' END WHERE id IN (9000001, 9000002, 9000003);
INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) VALUES
    (9000020, 9000020, 0), (9000030, 9000030, 0), (9000031, 9000031, 0), (9000032, 9000032, 0);
INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
    OVERRIDING SYSTEM VALUE VALUES
    (9000020, 9000020, 'user20@parity.example', 'Jane Doe 20', 'pbkdf2-sha256$1$AA$AA', 'admin', 'active', 'setup');
INSERT INTO own_portal.clients (id, organization_id, name, api_key, credit_limit_usd, status) OVERRIDING SYSTEM VALUE
    VALUES (9000001, 9000004, 'Client <with> one limit', 'parity-one-limit', 5000, 'active'),
        (9000002, 9000004, 'Client with its own', 'parity-own-limit', NULL, 'active'),
        (9000003, 9000001, 'Client of the others', 'parity-others', 10, 'active'),
        (9000004, 9000004, 'Alone', NULL, 100.25, 'active'), (9000005, 9000004, 'Suspended', NULL, NULL, 'suspended'),
        (9000006, 9000004, 'Another one', NULL, 0, 'active');
-- The keys that a client can be given. Each has the secret "secret of <key>", sealed with 32 times the byte 7.
INSERT INTO own_portal.api_credentials (id, organization_id, name, api_key, mode, secret_nonce, secret_ciphertext, created_by)
    OVERRIDING SYSTEM VALUE
    SELECT 9000100 + row_number() OVER (ORDER BY key), organization_id, key, key, 'live', decode(nonce, 'hex'), decode(secret, 'hex'), 'setup'
    FROM (VALUES
        ('parity-one-limit', 9000004, '010101010101010101010101', '0584eac5f5cbcc61b7f4ac40025e044885947a9135fb527e3145851c4b286866aab8743691c6b2e0c1d4'),
        ('parity-own-limit', 9000004, '020202020202020202020202', '69d18a753e9f95487c70f6d690ebb803e77c1f945dda43d9af7eefc53ac0441bd572a0e9880de253587a'),
        ('parity-others', 9000004, '030303030303030303030303', '569bc0713f5c7e2d1c60333d993e8b75c0539487d1e7e70fd0aa81f1ca9007ea7afbacdd6af31d'),
        ('parity-free-1', 9000004, '040404040404040404040404', '26564bba039d5b676e82ddaf7f18a7042fd1b82640bf8ad7ac56a8025772d3db1620cfed7839cc'),
        ('parity-free-2', 9000004, '050505050505050505050505', '9194e45ab4e95f5c86572d11f704fdcd7a207a6696f370d7e4a91656fa11ac9aafe8e9a88b7c14'),
        ('parity-free-3', 9000004, '060606060606060606060606', 'fee0ed62ebc9a282556d860b873461d7d6bae38baf614c8962999921e48d42c92a28ee546a6387')
        ) AS keys (key, organization_id, nonce, secret);
SELECT setval(pg_get_serial_sequence('own_portal.client_payments', 'id'), 9100000);
INSERT INTO own_portal.client_payments (client_id, amount_usd, recorded_by, created_at) VALUES
    (9000001, 250.5, 'setup', '2025-05-01Z'), (9000001, 99.99, 'setup', '2025-05-02Z'), (9000002, 1, 'setup', '2025-05-01Z');
INSERT INTO own_portal.bookings (booking_id, itinerary_id, client_id, property_id, checkin_date, checkout_date, status,
        total_amount, sale_usd, customer_first_name, customer_last_name, customer_email)
    SELECT 'PARITY-' || n, 'PARITY-' || n, key, 'made-up', '2027-06-01', '2027-06-03', status, amount, usd, 'Jane', 'Doe',
        'jane@guest.example'
    FROM (VALUES (1, 'parity-one-limit', 'CONFIRMED', 1000, 1100.1), (2, 'parity-one-limit', 'CANCELLED', 500, 550),
        (3, 'parity-one-limit', 'PENDING', 70.7, NULL), (4, 'parity-one-limit', 'BOOKING', 60, 66),
        (5, 'parity-own-limit', 'CONFIRMED', 20, 22.22), (6, 'parity-free-1', 'CONFIRMED', 90, 95.5)
        ) AS bookings (n, key, status, amount, usd);
INSERT INTO own_portal.client_credit_reservations (client_id, amount_usd, expires_at) VALUES
    (9000001, 33.33, '2099-01-01Z'), (9000001, 44.44, '2025-01-01Z');
INSERT INTO own_portal.client_retail_links (client_id, agency_id, credit_source, created_by) VALUES
    (9000001, 9000001, 'client', 'setup'), (9000002, 9000030, 'retail_ledger', 'setup'),
    (9000003, 9000020, 'client', 'setup');
INSERT INTO own_portal.retail_ledger (agency_id, booking_id, kind, amount, currency, note, created_by, created_at) VALUES
    (9000001, 9000101, 'booking', 101.5, 'USD', '', 'setup', '2025-03-01Z'),
    (9000001, NULL, 'payment', -40.25, 'USD', 'wire <1>', 'setup', '2025-03-02Z'),
    (9000001, 9000102, 'booking', 12, 'USD', '', 'setup', '2025-03-03Z'),
    (9000002, 9000103, 'booking', 4000, 'TRY', '', 'setup', '2025-03-01Z'),
    (9000010, 9000110, 'booking', 300, 'SAR', '', 'setup', '2025-03-01Z'),
    (9000030, NULL, 'adjustment', 75.25, 'USD', '', 'setup', '2025-03-01Z'),
    (9000031, NULL, 'payment', -60, 'USD', '', 'setup', '2025-03-01Z');

-- A booking of the others, and what every agency pays for its own. Most guests have left, four days ago or around that.
INSERT INTO own_portal.retail_bookings (id, agency_id, user_id, status, itinerary_id, property_id, hotel_name, checkin,
        checkout, nights, adults, guest_first_name, guest_last_name, guest_email, currency, net_total, sale_total, chain,
        supplier_total, supplier_currency, refundability, payment_method)
    OVERRIDING SYSTEM VALUE VALUES
    (9000120, 9000020, 9000020, 'confirmed', 'made-up-20', 'made-up', 'Hotel of the others', '2027-06-01', '2027-06-03', 2,
     2, 'John', 'Roe', 'john@guest.example', 'EUR', 120, 130, '[]', 90, 'USD', 'refundable', 'credit');
UPDATE own_portal.retail_bookings SET chain = jsonb_build_array(
        jsonb_build_object('agency_id', 9000001, 'percent', 5, 'net_total', net_total, 'credit_currency', 'USD',
            'credit_amount', net_total * 2 + 0.005),
        jsonb_build_object('agency_id', agency_id, 'percent', 4, 'net_total', net_total, 'credit_currency',
            CASE WHEN id = 9000106 THEN '' ELSE 'TRY' END, 'credit_amount', net_total * 40.126))
    WHERE agency_id = 9000002;
UPDATE own_portal.retail_bookings SET (checkin, checkout) = (now()::date - away - 2, now()::date - away)
    FROM (VALUES (9000101, 4), (9000102, 30), (9000103, 3), (9000106, 5), (9000108, 400), (9000110, 4), (9000120, 9)
        ) AS stays (booking_id, away) WHERE id = booking_id;
INSERT INTO own_portal.retail_disputes (id, booking_id, agency_id, user_id, category, complaint_source, description,
        requested_resolution, requested_amount, currency, status, sf_sync_status, sf_case_id, sf_case_number, sf_status,
        sf_attempts, sf_last_error, sf_synced_at, created_at)
    OVERRIDING SYSTEM VALUE
    SELECT 9000900 + n, booking_id, agency, user_id, 'other', 'hotel', 'What <happened> & why', 'A refund', amount, 'USD',
        status, sync, case_id, number, case_status, attempts, error, synced_at::timestamptz, '2025-04-01Z'::timestamptz
    FROM (VALUES (1, 9000101, 9000001, 9000001, 12.5, 'open', 'pending', NULL, NULL, NULL, 3, 'salesforce: <down>', NULL),
        (2, 9000103, 9000002, 9000002, NULL, 'in_review', 'synced', '500MADEUP1', '00000001', 'Assigned', 1, NULL,
         '2025-04-02Z'),
        (3, 9000110, 9000010, 9000004, 7, 'resolved', 'synced', '500MADEUP2', '00000002', 'Closed', 0, NULL, '2025-04-03Z'),
        (4, 9000120, 9000020, 9000020, 9, 'open', 'synced', '500MADEUP3', '00000003', 'New', 0, NULL, '2025-04-04Z')
        ) AS disputes (n, booking_id, agency, user_id, amount, status, sync, case_id, number, case_status, attempts, error,
            synced_at);
SELECT setval(pg_get_serial_sequence('own_portal.clients', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.client_retail_link_events', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.retail_agencies', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.retail_users', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.organization_audit_events', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.retail_booking_invoice_events', 'id'), 9100000);
