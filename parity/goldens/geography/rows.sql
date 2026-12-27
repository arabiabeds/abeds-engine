-- What an operator can correct of the map and of the tax names, one line each: which row it is, and what stands in it.
SELECT 'region ' || region_id AS row, (to_jsonb(o) - 'region_id' - 'updated_at')::text AS content
FROM own_portal.region_overrides o WHERE region_id LIKE 'parity-%'
UNION ALL
SELECT 'alias ' || id, (to_jsonb(a) - 'id' - 'created_at')::text FROM own_portal.region_aliases a WHERE id >= 9000000
UNION ALL
SELECT 'destination ' || destination_id, jsonb_build_object('drawn', ST_AsText(geometry_override::geometry), 'sent', ST_AsText(geometry::geometry),
    'by', geometry_updated_by, 'has_moment', geometry_updated_at IS NOT NULL)::text
FROM own_portal.destinations WHERE destination_id LIKE 'parity-%'
UNION ALL
SELECT 'tax type ' || code, (to_jsonb(t) - 'code' - 'updated_at')::text FROM own_portal.tax_types t WHERE code LIKE 'parity%'
UNION ALL
SELECT 'tax name ' || supplier_code || ': ' || name, (to_jsonb(m) - 'updated_at')::text FROM own_portal.tax_name_mappings m WHERE supplier_code LIKE 'parity%'
UNION ALL
SELECT 'notice ' || supplier_code, (to_jsonb(n) - 'updated_at')::text FROM own_portal.tax_supplier_notices n WHERE supplier_code LIKE 'parity%'
UNION ALL
SELECT 'unmapped ' || supplier_code || ': ' || name, seen_count::text FROM own_portal.tax_unmapped WHERE supplier_code LIKE 'parity%'
