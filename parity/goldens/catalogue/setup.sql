-- Rows the copied data has none of, and synthetic subjects in place of the copied ones, so that the
-- goldens hold no key and no customer.
SET search_path = own_portal, public;

-- Names an operator set: an alias, and overrides of the name, the full name, both and the country.
INSERT INTO region_aliases (region_id, alias) VALUES ('178043', 'Mecca'), ('178043', '  Mekke '), ('6053839', 'Kayseri');
INSERT INTO region_overrides (region_id, name, name_full, country_code) VALUES
    ('3051', 'Er Riyad', NULL, NULL), ('1680', NULL, 'Cidde, Suudi Arabistan', NULL),
    ('481', 'Antalya Merkez', 'Antalya Merkez, Türkiye', 'TR'), ('1639', NULL, '', NULL), ('654078240806088704', '', '', 'XX');
-- A region that belongs to no destination.
DELETE FROM destination_members WHERE region_id = '6244543';

-- A drawn outline, a moved centre, and a destination that is only a point with its own radius.
UPDATE destinations SET geometry_override = ST_Multi(ST_MakeEnvelope(55.1, 25.0, 55.3, 25.2, 4326))::geography
    WHERE destination_id = (SELECT destination_id FROM destination_members WHERE region_id = '6053839');
UPDATE destinations SET centre_override = 'SRID=4326;POINT(39.2 21.5)', geometry = NULL, geometry_override = NULL
    WHERE destination_id = (SELECT destination_id FROM destination_members WHERE region_id = '1680');
UPDATE destinations SET geometry = NULL, geometry_override = NULL, search_radius_m = 3000
    WHERE destination_id = (SELECT destination_id FROM destination_members WHERE region_id = '3051');
UPDATE destinations SET centre = NULL, centre_override = NULL
    WHERE destination_id = (SELECT destination_id FROM destination_members WHERE region_id = '481');
-- The pieces of every outline are cut on demand.
TRUNCATE destination_polygon_parts;

-- Hotels with something missing.
CREATE TEMP TABLE picked AS SELECT hotel_id, row_number() OVER (ORDER BY md5(hotel_id)) AS n FROM hotels;
UPDATE hotels SET name = NULL FROM picked p WHERE p.hotel_id = hotels.hotel_id AND n <= 300;
UPDATE hotels SET city = NULL, country_code = NULL FROM picked p WHERE p.hotel_id = hotels.hotel_id AND n BETWEEN 200 AND 900;
UPDATE hotels SET city = '' FROM picked p WHERE p.hotel_id = hotels.hotel_id AND n BETWEEN 901 AND 1200;
UPDATE hotels SET star_rating = NULL FROM picked p WHERE p.hotel_id = hotels.hotel_id AND n BETWEEN 1201 AND 2500;
UPDATE hotels SET star_rating = 0 FROM picked p WHERE p.hotel_id = hotels.hotel_id AND n BETWEEN 2501 AND 3500;
UPDATE hotels SET primary_property_id = NULL FROM picked p WHERE p.hotel_id = hotels.hotel_id AND n BETWEEN 3501 AND 3900;

-- Suppliers without a code, and one that is switched off.
UPDATE suppliers SET status = 'inactive' WHERE code = 'juniper_uat';
INSERT INTO suppliers (organization_id, name, code) VALUES (1, 'No code', NULL), (1, 'Blank code', '');

-- Properties with something missing, no supplier, and content of the wrong shape.
CREATE TEMP TABLE odd AS SELECT property_id, row_number() OVER (ORDER BY md5(property_id)) AS n FROM properties;
UPDATE properties SET supplier_id = NULL FROM odd o WHERE o.property_id = properties.property_id AND n <= 200;
UPDATE properties SET country_code = ' ' FROM odd o WHERE o.property_id = properties.property_id AND n BETWEEN 150 AND 400;
UPDATE properties SET country_code = lower(country_code) FROM odd o WHERE o.property_id = properties.property_id AND n BETWEEN 401 AND 500;
UPDATE properties p SET amenities = v.amenities::jsonb FROM odd o JOIN (VALUES
    (501, '"wifi"'), (502, '[]'), (503, '{}'), (504, '[{"name": 5}]'), (505, '[{"id": 5, "name": "Pool"}]'),
    (506, '{"9": {"ID": "9", "NAME": " Spa "}, "8": {"id": null, "name": "Bar"}}'), (507, '[null, {"name": "  "}, {"name": "Bar"}, {"name": "Bar"}]'),
    (508, '{"9": "Spa"}'), (509, '["Spa"]'), (510, 'null'), (511, '[{"name": "été"}, {"name": "Zoo"}, {"name": "zoo"}]')
) v (n, amenities) USING (n) WHERE p.property_id = o.property_id;
UPDATE properties p SET raw_payload = v.payload::jsonb FROM odd o JOIN (VALUES
    (601, '{}'), (603, '{"images": []}'),
    (604, '{"images": [{"links": {"350px": {"href": "b"}, "70px": {"href": "c"}}, "caption": "x"}, {"links": {"1000px": {"href": ""}, "70px": {"HREF": "c"}}, "hero_image": true}]}'),
    (605, '{"images": [{"links": {"2000px": {"href": "a"}}}, {"links": null}, {"caption": "no links"}, {"links": {"1000px": {"href": "d"}}, "category": "Lobby"}]}'),
    (606, '{"images": [{"links": {"1000px": {"href": "a"}}}, {"links": {"1000px": "b"}}]}'), (607, '{"images": [{"links": {"1000px": {"href": "a"}}, "caption": 7}]}'),
    (608, '{"images": [{"links": {"1000px": {"href": "a"}}, "category": 2.5, "caption": null, "hero_image": null}, {"links": {"1000px": {"href": "a"}}, "category": true}]}'),
    (609, '{"images": [null, {"LINKS": {"1000px": {"href": "a"}}, "Caption": "y", "Hero_Image": true, "category": 0}]}'), (610, '{"images": ["a"]}')
) v (n, payload) USING (n) WHERE p.property_id = o.property_id;

-- Rooms whose amenities are ids of the dictionary, as a converted room has them.
INSERT INTO amenity_defs (id, key, element) OVERRIDING SYSTEM VALUE VALUES
    (900001, 'blank', '{"id": "b", "name": "  "}'), (900002, 'bad', '{"id": "c", "name": 5}'),
    (900003, 'spaces', '{"id": "d", "name": " Sea view "}'), (900004, 'no name', '{"id": "e"}');
CREATE TEMP TABLE converted AS
    SELECT room_id, row_number() OVER (ORDER BY md5(room_id)) AS n FROM rooms ORDER BY md5(room_id) LIMIT 20000;
UPDATE rooms r SET amenities = NULL, amenity_ids = CASE n % 9
        WHEN 0 THEN '{}' WHEN 1 THEN '{900001}' WHEN 2 THEN '{900003,900002}' WHEN 3 THEN '{900003,999999}' WHEN 4 THEN '{900004,900003}'
        ELSE ARRAY(SELECT id FROM amenity_defs WHERE id < 900000 AND (id * 31 + n) % 7 < 3 ORDER BY id DESC) END
    FROM converted c WHERE c.room_id = r.room_id;
-- Rooms the tagger could not size, or that have no tags at all.
UPDATE room_tags t SET max_occupancy = 0 FROM converted c WHERE c.room_id = t.room_id AND n BETWEEN 1 AND 6000;
UPDATE rooms r SET occupancy = v.occupancy::jsonb FROM converted c JOIN (VALUES
    (1, '{"max_allowed": {"total": "4"}}'), (2, '{"max_allowed": {"TOTAL": 4, "adults": 2}}'), (3, 'null'), (4, '[]'),
    (5, '{"max_allowed": {"total": 4, "adults": 2.5}}'), (6, '{"max_allowed": null}'), (7, '{"max_allowed": {"total": 3}}')
) v (n, occupancy) USING (n) WHERE r.room_id = c.room_id;
DELETE FROM room_tags t USING converted c WHERE c.room_id = t.room_id AND n BETWEEN 5001 AND 7000;
UPDATE room_tags t SET room_category = ' balcony ', view_type = 'KITCHEN', has_balcony = true, has_kitchen = true
    FROM converted c WHERE c.room_id = t.room_id AND n BETWEEN 7001 AND 7500;

-- Subjects of the supplier rules: clients by key, and a chain of agencies.
DELETE FROM supplier_access_rules;
DELETE FROM supplier_accounts;
UPDATE clients SET api_key = 'copied-' || id, country_code = NULL;
INSERT INTO clients (organization_id, name, api_key, country_code) VALUES
    (1, 'Free', 'key-free', 'SA'), (1, 'Some', 'key-some', NULL), (1, 'Nothing', 'key-nothing', 'AE'), (1, 'No key', NULL, 'TR');
INSERT INTO retail_agencies (organization_id, parent_id, name, commission_percent, country_code) VALUES (1, NULL, 'Root', NULL, 'SA');
INSERT INTO retail_agencies (organization_id, parent_id, name, commission_percent) SELECT 1, id, 'Child', 5 FROM retail_agencies WHERE name = 'Root';
INSERT INTO retail_agencies (organization_id, parent_id, name, commission_percent, country_code) SELECT 1, id, 'Grandchild', 5, 'EG' FROM retail_agencies WHERE name = 'Child';
INSERT INTO supplier_access_rules (organization_id, client_id, supplier_codes)
    SELECT 1, id, CASE name WHEN 'Some' THEN '{juniper,expedia}' WHEN 'No key' THEN '{iol}' ELSE '{}' END::text[] FROM clients WHERE name IN ('Some', 'Nothing', 'No key');
INSERT INTO supplier_access_rules (organization_id, retail_agency_id, supplier_codes)
    SELECT 1, id, CASE name WHEN 'Root' THEN '{iol,expedia}' ELSE '{}' END::text[] FROM retail_agencies WHERE name IN ('Root', 'Grandchild');
INSERT INTO supplier_accounts (supplier_id, adapter_id, code, name, enabled, client_id, retail_agency_id, secret_ciphertext, secret_nonce, secret_key_version)
    SELECT p.supplier_id, p.adapter_id, v.code, v.code, v.enabled,
           (SELECT id FROM clients WHERE name = v.client), (SELECT id FROM retail_agencies WHERE name = v.agency), 'x', '\x000000000000000000000000', 1
    FROM (VALUES ('expedia', 'free', true, 'Free', NULL), ('expedia', 'some', false, 'Some', NULL), ('expedia', 'spare', true, NULL, NULL),
                 ('iol', 'root', true, NULL, 'Root'), ('iol', 'keyless', true, 'No key', NULL), ('juniper_uat', 'child', false, NULL, 'Child')) v (supplier, code, enabled, client, agency)
    JOIN suppliers s ON s.code = v.supplier JOIN supplier_adapter_profiles p ON p.supplier_id = s.id;

-- An organization whose searches are not in dollars.
UPDATE organizations SET default_currency = 'EUR' WHERE id = 400;

-- The accounts of our staff and the tokens of our programs keep their rights and nothing else.
UPDATE portal_users SET username = 'staff-' || id, password_hash = 'pbkdf2-sha256$1$AA$AA', created_by = 'setup', updated_by = 'setup';
UPDATE internal_api_tokens SET display_name = 'token ' || id, token_hash = sha256(convert_to('nobody knows ' || id, 'UTF8'));

-- What suppliers sent and nobody has mapped. Only the names that came with the program stay.
DELETE FROM tax_unmapped;
