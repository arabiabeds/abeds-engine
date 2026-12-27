-- The rows of the made-up agencies, one line each: which row it is, and what stands in it.
SELECT 'agency ' || id AS row, (to_jsonb(a) - 'id')::text AS content
FROM own_portal.retail_agencies a WHERE id >= 9000000
UNION ALL
SELECT 'closure ' || ancestor_id || ' ' || descendant_id, depth::text
FROM own_portal.retail_agency_closure WHERE descendant_id >= 9000000
UNION ALL
SELECT 'user ' || id, (to_jsonb(u) - 'id' - 'password_hash')::text
FROM own_portal.retail_users u WHERE agency_id >= 9000000
UNION ALL
SELECT 'password ' || id, password_hash FROM own_portal.retail_users WHERE agency_id >= 9000000
UNION ALL
SELECT 'ledger ' || id, (to_jsonb(l) - 'id')::text FROM own_portal.retail_ledger l WHERE agency_id >= 9000000
UNION ALL
SELECT 'logo ' || agency_id, content_type || ' ' || coalesce(updated_by, '')
FROM own_portal.retail_agency_logos WHERE agency_id >= 9000000
UNION ALL
SELECT 'link ' || agency_id, (to_jsonb(k) - 'agency_id')::text
FROM own_portal.client_retail_links k WHERE agency_id >= 9000000
