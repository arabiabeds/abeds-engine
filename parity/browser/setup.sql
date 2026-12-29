-- The made-up people who click through the pages: three of the portal, and an agency of the retail site with its agent.
-- The password of all of them is "made-up-password". clean.sql takes them out again. There is a partner too, with the key
-- "browser-partner" and the secret "made-up-secret", sealed with the credentials key of the tests.
INSERT INTO own_portal.portal_users (id, username, password_hash, role, organization_id, status) OVERRIDING SYSTEM VALUE
    SELECT 9000010 + n, username, 'pbkdf2-sha256$1000$bWFkZS11cCBzYWx0IDEyMw$APW0uU5xeVHBRAgRc4AOSbiKZS6WjMKxMtQEMS1p2uM',
        role, organization_id, 'active'
    FROM (VALUES (1, 'browser-viewer', 'viewer', 1), (2, 'browser-operator', 'operator', 1),
        (3, 'browser-owner', 'platform_owner', NULL)) AS users (n, username, role, organization_id);
INSERT INTO own_portal.retail_agencies (id, organization_id, name, default_language, default_currency, status,
        credit_currency, credit_limit, card_commission_mode, created_by)
    OVERRIDING SYSTEM VALUE VALUES
    (9000011, 1, 'Made-up Travel', 'en', 'USD', 'active', 'USD', 10000, 'invoice_refund', 'setup');
INSERT INTO own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) VALUES (9000011, 9000011, 0);
INSERT INTO own_portal.retail_users (id, agency_id, email, full_name, password_hash, role, status, created_by)
    OVERRIDING SYSTEM VALUE VALUES
    (9000011, 9000011, 'agent@browser.example', 'Made-up Agent',
     'pbkdf2-sha256$1000$bWFkZS11cCBzYWx0IDEyMw$APW0uU5xeVHBRAgRc4AOSbiKZS6WjMKxMtQEMS1p2uM', 'admin', 'active', 'setup');
INSERT INTO own_portal.api_credentials (id, organization_id, name, api_key, mode, secret_nonce, secret_ciphertext, created_by)
    OVERRIDING SYSTEM VALUE VALUES
    (9000011, 1, 'Made-up partner', 'browser-partner', 'live', decode('010101010101010101010101', 'hex'),
     decode('1b80edd2bdca9c23a2b1bf5315435569dc2d902b30133c010193bbd36be4', 'hex'), 'browser-setup');
