-- The clone has the regions of Expedia only. These are the zones that Juniper would have, one for every city that it writes
-- into its hotels, and every so many of them is a difficult one.
INSERT INTO own_portal.regions (region_id, type, name, supplier_id, supplier_code)
SELECT 'zone-' || n, 'zone', name, (SELECT id FROM own_portal.suppliers WHERE code = 'juniper'), n
FROM (
    SELECT min(city) AS name, row_number() OVER (ORDER BY lower(city) COLLATE "C") AS n
    FROM own_portal.properties
    WHERE supplier_id = (SELECT id FROM own_portal.suppliers WHERE code = 'juniper') AND btrim(city) <> ''
    GROUP BY lower(city)
) AS cities;

-- Another zone with the same name.
INSERT INTO own_portal.regions (region_id, type, name, supplier_id, supplier_code)
SELECT region_id || '-namesake', type, upper(name), supplier_id, supplier_code || '-namesake'
FROM own_portal.regions
WHERE region_id LIKE 'zone-%' AND supplier_code::int % 20 = 0;

-- Another zone whose name differs by its accents, with some of the hotels.
INSERT INTO own_portal.regions (region_id, type, name, supplier_id, supplier_code)
SELECT region_id || '-accents', type, translate(name, 'aeiou', 'áéíóú'), supplier_id, supplier_code || '-accents'
FROM own_portal.regions
WHERE region_id LIKE 'zone-%' AND supplier_code ~ '^[0-9]+$' AND right(supplier_code, 1) IN ('2', '4', '7');
UPDATE own_portal.properties p
SET city = z.name
FROM own_portal.regions z
WHERE z.region_id LIKE 'zone-%-accents' AND p.supplier_id = z.supplier_id
  AND lower(translate(p.city, 'aeiou', 'áéíóú')) = lower(z.name) AND ('x' || substr(md5(p.property_id), 1, 6))::bit(24)::int % 5 < 2;

INSERT INTO own_portal.destinations (destination_id, primary_region_id)
SELECT 'D-' || region_id, region_id FROM own_portal.regions WHERE region_id LIKE 'zone-%';
INSERT INTO own_portal.destination_members (region_id, destination_id)
SELECT region_id, 'D-' || region_id FROM own_portal.regions WHERE region_id LIKE 'zone-%';

-- The regions that are called like a zone.
CREATE TEMPORARY VIEW namesake AS
SELECT z.region_id AS zone_id, split_part(z.supplier_code, '-', 1)::int AS n, r.region_id, m.destination_id,
       row_number() OVER (PARTITION BY z.region_id ORDER BY r.region_id COLLATE "C") AS place
FROM own_portal.regions z
JOIN own_portal.regions r ON lower(unaccent(r.name)) = lower(unaccent(z.name)) AND r.region_id NOT LIKE 'zone-%'
JOIN own_portal.destination_members m ON m.region_id = r.region_id
WHERE z.region_id LIKE 'zone-%';

-- Another region of Expedia that is called so too, in the first part of its full name, with most of the hotels.
INSERT INTO own_portal.regions (region_id, type, name, name_full, supplier_id, supplier_code)
SELECT 'twin-' || n, 'neighborhood', 'Old ' || z.name, z.name || ' , Somewhere', r.supplier_id, 'twin-' || n
FROM namesake s
JOIN own_portal.regions z ON z.region_id = s.zone_id
JOIN own_portal.regions r ON r.region_id = s.region_id
WHERE s.place = 1 AND s.zone_id = 'zone-' || s.n AND s.n % 3 = 0;
INSERT INTO own_portal.destinations (destination_id, primary_region_id)
SELECT 'D-' || region_id, region_id FROM own_portal.regions WHERE region_id LIKE 'twin-%';
INSERT INTO own_portal.destination_members (region_id, destination_id)
SELECT region_id, 'D-' || region_id FROM own_portal.regions WHERE region_id LIKE 'twin-%';
INSERT INTO own_portal.region_properties (region_id, property_id)
SELECT 'twin-' || s.n, p.property_id
FROM namesake s
JOIN own_portal.region_properties p USING (region_id)
WHERE s.place = 1 AND s.zone_id = 'zone-' || s.n AND s.n % 3 = 0
  AND ('x' || substr(md5(p.property_id), 1, 6))::bit(24)::int % (2 + s.n % 12) <> 0;

-- Zones that somebody has put together with a region already, and regions that have another zone.
UPDATE own_portal.destination_members m
SET destination_id = s.destination_id
FROM namesake s
WHERE m.region_id = s.zone_id AND s.place = 1 AND s.n % 17 = 0;
INSERT INTO own_portal.regions (region_id, type, name, supplier_id, supplier_code)
SELECT 'other-' || n, 'zone', 'Somewhere else ' || n, (SELECT id FROM own_portal.suppliers WHERE code = 'juniper'), 'other-' || n
FROM namesake
WHERE place = 1 AND n % 13 = 0 AND zone_id = 'zone-' || n;
INSERT INTO own_portal.destination_members (region_id, destination_id)
SELECT 'other-' || n, destination_id FROM namesake WHERE place = 1 AND n % 13 = 0 AND zone_id = 'zone-' || n;

-- What operators have said no to, and what still waits although there is nothing left to decide.
INSERT INTO own_portal.mapping_proposals (entity_type, id_a, id_b, score, status, decided_by, decided_at)
SELECT 'destination', 'D-' || zone_id, destination_id, 0.9, 'rejected', 'op', now() FROM namesake WHERE place = 1 AND n % 11 = 0;
INSERT INTO own_portal.mapping_proposals (entity_type, id_a, id_b, score, signals)
SELECT 'destination', 'D-' || zone_id, 'D-gone', 0.7, '["zone_name"]' FROM namesake WHERE place = 1 AND n % 9 = 0;
INSERT INTO own_portal.mapping_proposals (entity_type, id_a, id_b, score, signals)
SELECT 'destination', 'D-' || zone_id, destination_id, 0.6, '["zone_name", "few_hotels"]' FROM namesake WHERE place = 1 AND n % 17 IN (0, 1)
ON CONFLICT DO NOTHING;
