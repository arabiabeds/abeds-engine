-- Puts the properties of properties.jsonl.gz into an empty database, each in a hotel of its own.
INSERT INTO own_portal.properties
    (property_id, name, city, country_code, phone, latitude, longitude, supplier_id, supplier_code, raw_payload)
SELECT p.property_id, p.name, p.city, p.country_code, p.phone, p.latitude, p.longitude, s.id, p.property_id,
       CASE WHEN p.images IS NOT NULL THEN jsonb_build_object('images', p.images) END
FROM jsonb_to_recordset($1::text::jsonb) AS p (
    property_id text, supplier text, name text, city text, country_code text, phone text, latitude numeric,
    longitude numeric, images jsonb)
JOIN own_portal.suppliers s ON s.code = p.supplier;

INSERT INTO own_portal.hotels (hotel_id, primary_property_id, name) SELECT property_id, property_id, name FROM own_portal.properties;

INSERT INTO own_portal.hotel_members (property_id, hotel_id, method)
SELECT property_id, property_id, 'auto_singleton' FROM own_portal.properties;

-- Pairs of hotels in Bahrain, of which two in three wait and are good enough.
INSERT INTO own_portal.mapping_proposals (entity_type, id_a, id_b, score, status)
SELECT 'hotel', least(a, b), greatest(a, b), (ARRAY[0.75, 0.93, 0.74])[place % 3 + 1],
       CASE WHEN place % 7 = 0 THEN 'rejected' ELSE 'pending' END
FROM (
    SELECT property_id AS a, lead(property_id) OVER (ORDER BY property_id) AS b,
           row_number() OVER (ORDER BY property_id) AS place
    FROM own_portal.properties
    WHERE country_code = 'BH'
) p
WHERE b IS NOT NULL AND place % 2 = 0;
