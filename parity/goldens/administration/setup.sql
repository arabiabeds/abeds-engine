-- What the administration finds besides ../operator/setup.sql: a program that manages accounts and tokens, more accounts
-- to change, and the addresses that load photos.
INSERT INTO own_portal.internal_api_tokens (id, organization_id, display_name, token_hash, scopes)
    OVERRIDING SYSTEM VALUE
    SELECT 9000010 + n, organization_id, name, sha256(convert_to('abeds_int_made-up-' || name, 'UTF8')), scopes::jsonb
    FROM (VALUES (1, 9000004, 'manages', '["tokens:manage","users:manage","suppliers:read"]'),
        (2, 9000001, 'manages others', '["tokens:manage","users:manage","suppliers:read","suppliers:write"]')
        ) AS tokens (n, organization_id, name, scopes);
-- The newest is listed first, so no two are of the same moment.
UPDATE own_portal.internal_api_tokens SET created_at = '2026-01-01Z'::timestamptz + (id - 9000000) * interval '1 minute'
    WHERE id BETWEEN 9000000 AND 9000099;
INSERT INTO own_portal.portal_users (id, username, password_hash, role, organization_id, status, created_by, updated_by)
    OVERRIDING SYSTEM VALUE
    SELECT 9000010 + n, 'parity-made-up-' || n, 'pbkdf2-sha256$1$AA$AA', role, organization_id, status, 'setup', 'setup'
    FROM (VALUES (1, 'viewer', 9000004, 'active'), (2, 'operator', 9000004, 'active'), (3, 'developer', 9000004, 'active'),
        (4, 'platform_owner', NULL, 'active'), (5, 'operator', 9000001, 'active'), (6, 'viewer', 9000004, 'disabled')
        ) AS users (n, role, organization_id, status);
INSERT INTO own_portal.image_cdn_allowlist (id, cidr, label, client_id, enabled, created_by) OVERRIDING SYSTEM VALUE VALUES
    (9000001, '203.0.113.0/24', 'Client <A> & Co', 'parity-one-limit', TRUE, 'setup'),
    (9000002, '2001:db8::/32', 'Çınar', NULL, FALSE, ''),
    (9000003, '198.51.100.7', 'one address', NULL, TRUE, 'setup');
INSERT INTO own_portal.image_cdn_usage_daily (day, client_ip, allowlist_id, outcome, requests, bytes)
    SELECT (now() AT TIME ZONE 'UTC')::date - ago, ip, range, outcome, 1000 - n, n * 1000003
    FROM (VALUES (1, 0, '203.0.113.9', 9000001, 'ok'), (2, 0, '192.0.2.1', 0, 'denied'), (3, 1, '203.0.113.9', 9000001, 'ok'),
        (4, 1, '203.0.113.9', 9000001, 'missing'), (5, 29, '198.51.100.7', 9000003, 'ok'), (6, 30, '198.51.100.7', 8999999, 'ok'),
        (7, 31, '198.51.100.7', 9000003, 'ok'), (8, 365, '2001:db8::1', 9000002, 'ok'), (9, 366, '2001:db8::1', 9000002, 'ok'),
        (10, 367, '2001:db8::1', 9000002, 'ok')) AS made_up (n, ago, ip, range, outcome);
SELECT setval(pg_get_serial_sequence('own_portal.portal_users', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.internal_api_tokens', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.api_credentials', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.image_cdn_allowlist', 'id'), 9100000);
