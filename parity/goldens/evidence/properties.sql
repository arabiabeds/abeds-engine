-- The properties that the jobs look at, out of the clone. Some of them come with their photos, from all kinds of hosts.
WITH photos AS (
    SELECT p.property_id, s.code, i.photo->'links'->'1000px'->>'href' AS url, i.photo->>'category' AS category
    FROM own_portal.properties p
    JOIN own_portal.suppliers s ON s.id = p.supplier_id
    JOIN own_portal.hotel_members m ON m.property_id = p.property_id
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(p.raw_payload->'images') = 'array' THEN p.raw_payload->'images' ELSE '[]' END) AS i (photo)
    WHERE p.country_code IN ('BH', 'QA') AND s.code IN ('expedia', 'juniper', 'hyperguest')
), kinds AS (
    SELECT property_id, row_number() OVER (PARTITION BY kind ORDER BY property_id) AS place
    FROM (
        SELECT DISTINCT property_id,
               code || CASE WHEN category = 'logo' THEN ' logo' ELSE substring(url FROM '[a-z0-9]+\.[a-z]+/') END AS kind
        FROM photos
        WHERE url LIKE 'https://%') k
), shown AS (
    SELECT DISTINCT property_id FROM kinds WHERE place <= 3
)
SELECT jsonb_build_object(
    'property_id', p.property_id, 'supplier', s.code, 'name', p.name, 'city', p.city, 'country_code', p.country_code,
    'phone', p.phone, 'latitude', p.latitude, 'longitude', p.longitude) || (
        SELECT CASE WHEN count(*) > 0 THEN jsonb_build_object('images', jsonb_agg(
                   jsonb_build_object('links', i.photo->'links', 'category', i.photo->'category') ORDER BY i.place))
               ELSE '{}' END
        FROM shown, jsonb_array_elements(p.raw_payload->'images') WITH ORDINALITY AS i (photo, place)
        WHERE shown.property_id = p.property_id AND i.place <= 30)
FROM own_portal.properties p
JOIN own_portal.suppliers s ON s.id = p.supplier_id
JOIN own_portal.hotel_members m ON m.property_id = p.property_id
WHERE s.code = 'expedia' AND p.country_code IN ('JO', 'OM', 'BH')
   OR p.property_id IN (SELECT property_id FROM shown)
   OR s.code = 'juniper' AND p.country_code = 'OM' AND p.property_id LIKE '%7'
ORDER BY p.property_id
