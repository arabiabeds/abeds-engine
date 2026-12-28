-- What the requests of operators can change, one line each: which row it is, and what stands in it.
SELECT 'agency ' || id AS row, (to_jsonb(a) - 'id')::text AS content
FROM own_portal.retail_agencies a WHERE id >= 9000000
UNION ALL
SELECT 'closure ' || ancestor_id || ' ' || descendant_id, depth::text
FROM own_portal.retail_agency_closure WHERE descendant_id >= 9000000
UNION ALL
SELECT 'user ' || id, (to_jsonb(u) - 'id' - 'password_hash')::text
FROM own_portal.retail_users u WHERE agency_id >= 9000000
UNION ALL
SELECT 'ledger ' || id, (to_jsonb(l) - 'id')::text FROM own_portal.retail_ledger l WHERE agency_id >= 9000000
UNION ALL
SELECT 'setting ' || key, value || ' by ' || coalesce(updated_by, '') FROM own_portal.retail_settings
UNION ALL
SELECT 'visit ' || id, (to_jsonb(v) - 'id')::text
FROM own_portal.organization_audit_events v WHERE actor_id LIKE 'parity-%'
UNION ALL
SELECT 'token ' || id, (last_used_at IS NOT NULL)::text FROM own_portal.internal_api_tokens WHERE id >= 9000000
UNION ALL
SELECT 'invoice ' || booking_id, (to_jsonb(i) - 'data')::text || md5(data)
FROM own_portal.retail_booking_invoices i WHERE booking_id >= 9000000
UNION ALL
SELECT 'invoice event ' || id, (to_jsonb(e) - 'id')::text
FROM own_portal.retail_booking_invoice_events e WHERE booking_id >= 9000000
UNION ALL
SELECT 'client ' || id, (to_jsonb(c) - 'id')::text FROM own_portal.clients c WHERE id >= 9000000
UNION ALL
SELECT 'client payment ' || id, (to_jsonb(p) - 'id')::text FROM own_portal.client_payments p WHERE client_id >= 9000000
UNION ALL
SELECT 'link ' || client_id, to_jsonb(l)::text FROM own_portal.client_retail_links l WHERE client_id >= 9000000
UNION ALL
SELECT 'link event ' || id, (to_jsonb(e) - 'id')::text
FROM own_portal.client_retail_link_events e WHERE client_id >= 9000000
UNION ALL
SELECT 'organization ' || id, default_currency FROM own_portal.organizations WHERE id >= 9000000
UNION ALL
SELECT 'supplier ' || id, (to_jsonb(s) - 'id')::text FROM own_portal.suppliers s WHERE id >= 9000000
UNION ALL
SELECT 'terms ' || supplier_id, to_jsonb(t)::text FROM own_portal.supplier_commercial_terms t WHERE supplier_id >= 9000000
UNION ALL
SELECT 'profile ' || id, (to_jsonb(p) - 'id' - 'secret_ciphertext' - 'secret_nonce')::text
    || CASE WHEN secret_ciphertext IS NULL THEN '' ELSE ' sealed' END
FROM own_portal.supplier_adapter_profiles p WHERE supplier_id >= 9000000
UNION ALL
SELECT 'account ' || id, (to_jsonb(a) - 'id' - 'secret_ciphertext' - 'secret_nonce')::text
FROM own_portal.supplier_accounts a WHERE supplier_id >= 9000000
UNION ALL
SELECT 'rule ' || id, (to_jsonb(r) - 'id')::text
FROM own_portal.supplier_access_rules r WHERE organization_id >= 9000000
UNION ALL
SELECT 'rule event ' || id, (to_jsonb(e) - 'id')::text
FROM own_portal.supplier_access_rule_events e WHERE organization_id >= 9000000
UNION ALL
SELECT 'look at ' || profile_id || ' ' || row_number() OVER (PARTITION BY profile_id ORDER BY id),
    (to_jsonb(l) - 'id')::text
FROM own_portal.supplier_credential_read_audit l WHERE supplier_id >= 9000000
