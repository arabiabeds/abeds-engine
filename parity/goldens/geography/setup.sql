-- What the corrections of the map and the tax names find besides ../operator/setup.sql: programs that may read or write
-- them, regions with and without a destination, and tax names of suppliers that do not exist.
INSERT INTO own_portal.internal_api_tokens (id, organization_id, display_name, token_hash, scopes)
    OVERRIDING SYSTEM VALUE
    SELECT 9000020 + n, 9000004, name, sha256(convert_to('abeds_int_made-up-' || name, 'UTF8')), scopes::jsonb
    FROM (VALUES (1, 'maps', '["mapping:read","mapping:write"]'), (2, 'reads maps', '["mapping:read"]')) AS tokens (n, name, scopes);
INSERT INTO own_portal.regions (region_id, type, name, name_full, country_code, center_latitude, center_longitude) VALUES
    ('parity-city', 'city', 'Parity Makkah', 'Parity Makkah, Made-up Province', 'XP', 21.4, 39.8),
    ('parity-north', 'neighborhood', 'Parity North', 'Parity North, Parity Makkah, Made-up Province', 'XP', 21.5, 39.8),
    ('parity-south', 'neighborhood', 'Parity South', NULL, 'XP', 21.3, 39.8),
    ('parity-wide', 'multi_city_vicinity', 'Parity Makkah and around', 'Parity Makkah and around', 'XQ', 21.4123456, 39.8765432),
    ('parity-sure', 'City', 'Parity 100%_\ sure', '', 'xp', NULL, NULL),
    ('parity-nowhere', 'point_of_interest', 'Çeşme <Parity> & Co', NULL, NULL, -33.9, 151.2),
    ('parity-same-1', 'city', 'Parity Same', 'Parity Same', 'XP', 1, 1),
    ('parity-same-2', 'city', 'Parity Same', 'Parity Same', 'XP', 2, 2);
INSERT INTO own_portal.region_properties (region_id, property_id)
    SELECT region_id, property_id FROM (VALUES ('parity-city', 5), ('parity-north', 2), ('parity-wide', 7)) AS wanted (region_id, n)
    JOIN (SELECT property_id, row_number() OVER (ORDER BY property_id) AS place FROM own_portal.properties) AS properties ON place <= n;
INSERT INTO own_portal.destinations (destination_id, primary_region_id, name, country_code, geometry, geometry_updated_by, geometry_updated_at)
    VALUES ('parity-d-city', 'parity-city', 'Parity Makkah', 'XP', ST_Multi(ST_MakeEnvelope(39.7, 21.3, 39.9, 21.5, 4326))::geography, 'sync', '2026-01-01Z'),
    ('parity-d-north', 'parity-north', 'Parity North', 'XP', NULL, NULL, NULL),
    ('parity-d-wide', 'parity-wide', 'Parity Makkah and around', 'XQ', NULL, NULL, NULL);
INSERT INTO own_portal.destination_members (region_id, destination_id) VALUES
    ('parity-city', 'parity-d-city'), ('parity-south', 'parity-d-city'), ('parity-north', 'parity-d-north'), ('parity-wide', 'parity-d-wide');
UPDATE own_portal.destinations SET geometry_override = ST_Multi(ST_MakeEnvelope(39, 21, 40, 22, 4326))::geography, geometry_updated_by = 'setup',
    geometry_updated_at = '2026-01-01Z' WHERE destination_id = 'parity-d-wide';
INSERT INTO own_portal.region_overrides (region_id, name, notes, updated_by) VALUES ('parity-south', 'Parity Güney', 'As the hotels say.', 'setup');
INSERT INTO own_portal.region_aliases (id, region_id, alias, created_by) OVERRIDING SYSTEM VALUE VALUES
    (9000001, 'parity-city', 'Parity Mecca', 'setup'), (9000002, 'parity-city', 'مكة المختلقة', NULL), (9000003, 'parity-north', 'Kuzey 100%', 'setup');
INSERT INTO own_portal.tax_types (code, category, label_en, label_tr, updated_by) VALUES
    ('parity_city_tax', 'tax', 'City tax <A>', 'Şehir vergisi', 'setup'), ('parity_towels', 'other', 'Towels', 'Havlu', '');
INSERT INTO own_portal.tax_name_mappings (supplier_code, name, tax_type, updated_by) VALUES
    ('parity-one', 'city tax', 'parity_city_tax', 'setup'), ('parity-one', 'şehir vergisi', 'parity_city_tax', ''), ('parity-two', 'vat', 'taxes', 'setup');
INSERT INTO own_portal.tax_supplier_notices (supplier_code, notice, updated_by) VALUES ('parity-two', 'tax_recovery', 'setup');
INSERT INTO own_portal.tax_unmapped (supplier_code, name, first_seen_at, last_seen_at, seen_count)
    SELECT 'parity-one', 'unknown ' || n, '2026-01-01Z'::timestamptz, '2026-01-01Z'::timestamptz + (n % 4) * interval '1 day', n FROM generate_series(1, 9) n
    UNION ALL SELECT 'parity-one', 'city tax', '2026-01-01Z', '2026-01-01Z', 3;
SELECT setval(pg_get_serial_sequence('own_portal.region_aliases', 'id'), 9100000);
