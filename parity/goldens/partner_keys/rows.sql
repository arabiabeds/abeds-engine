-- What can change about the keys, one line each: which row it is, and what stands in it. A secret only says that it is
-- there.
SELECT 'key ' || id AS row, (to_jsonb(c) - 'id' - 'secret_ciphertext' - 'secret_nonce' - 'previous_secret_ciphertext'
        - 'previous_secret_nonce')::text || concat_ws(' ', length(secret_ciphertext), length(secret_nonce),
        length(previous_secret_ciphertext), length(previous_secret_nonce)) AS content
FROM own_portal.api_credentials c WHERE organization_id >= 9000000
UNION ALL
SELECT 'event ' || id, (to_jsonb(e) - 'id')::text FROM own_portal.api_credential_events e WHERE organization_id >= 9000000
UNION ALL
SELECT 'client ' || id, (to_jsonb(c) - 'id')::text FROM own_portal.clients c WHERE id >= 9000000
