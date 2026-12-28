-- What the back office finds besides ../operator/setup.sql and ../operator/suppliers.sql: two suppliers who can be written
-- to, and the clients who are told about their bookings. The bookings themselves come with the requests.
INSERT INTO own_portal.supplier_adapter_profiles (id, supplier_id, adapter_id, enabled, configuration)
    OVERRIDING SYSTEM VALUE VALUES
    (9000001, 9000001, 1, TRUE, '{"change_request_email": " supplier@parity.example "}'),
    (9000002, 9000002, 2, TRUE, '{"change_request_email": "bounce@parity.example"}');
INSERT INTO own_portal.partner_webhook_subscriptions (client_id, url, events, secret_ciphertext, secret_nonce)
SELECT key, 'https://client.parity.example/hook', events::text[], '\x00', '\x00'
FROM (VALUES ('parity-one-limit', '{}'), ('parity-own-limit', '{booking.confirmed,booking.cancelled}')
    ) AS hooks (key, events);
