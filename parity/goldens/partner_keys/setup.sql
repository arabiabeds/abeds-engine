-- More clients to give keys to, the key that our documentation prints, one of another organization and one of a developer,
-- after ../operator/setup.sql. Each secret is "secret of parity-one-limit", sealed as there.
INSERT INTO own_portal.clients (id, organization_id, name, credit_limit_usd, status) OVERRIDING SYSTEM VALUE
    SELECT 9000100 + n, 9000004, 'Key client ' || n, 100, 'active' FROM generate_series(1, 4) AS n;
INSERT INTO own_portal.api_credentials (id, organization_id, portal_user_id, name, api_key, mode, secret_nonce, secret_ciphertext,
        created_by)
    OVERRIDING SYSTEM VALUE
    SELECT 9000200 + n, k.organization_id, user_id, 'Setup <' || n || '>', key, k.mode, secret_nonce, secret_ciphertext, 'setup'
    FROM (VALUES (1, 9000004, NULL, 'abeds_test_pk_7f3c1d29', 'test'), (2, 9000001, NULL, 'parity-others-key', 'test'),
            (3, 9000004, 9000001, 'parity-developer', 'test')) AS k (n, organization_id, user_id, key, mode),
        own_portal.api_credentials WHERE api_key = 'parity-one-limit';
SELECT setval(pg_get_serial_sequence('own_portal.api_credentials', 'id'), 9100000),
    setval(pg_get_serial_sequence('own_portal.api_credential_events', 'id'), 9100000);
