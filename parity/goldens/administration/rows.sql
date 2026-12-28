-- What the administration can change, one line each: which row it is, and what stands in it. A password and a secret only
-- say that they are there.
SELECT 'account ' || id AS row, (to_jsonb(u) - 'id' - 'password_hash')::text || (password_hash ~ '^pbkdf2-sha256\$210000\$') AS content
FROM own_portal.portal_users u WHERE id >= 9000000
UNION ALL
SELECT 'token ' || id, (to_jsonb(t) - 'id' - 'token_hash' - 'last_used_at')::text || (last_used_at IS NOT NULL)
FROM own_portal.internal_api_tokens t WHERE id >= 9000000
UNION ALL
SELECT 'key ' || id, (to_jsonb(c) - 'id' - 'api_key' - 'secret_ciphertext' - 'secret_nonce')::text || left(api_key, 14)
    || length(api_key) || ' ' || length(secret_ciphertext) || ' ' || length(secret_nonce)
FROM own_portal.api_credentials c WHERE id >= 9000000
UNION ALL
SELECT 'range ' || id, (to_jsonb(r) - 'id')::text FROM own_portal.image_cdn_allowlist r WHERE id >= 9000000
