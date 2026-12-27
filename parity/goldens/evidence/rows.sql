-- What the jobs have left behind.
SELECT line
FROM (
    SELECT 'building' AS kind, building_id AS id, 0 AS rank,
           jsonb_build_object('building', building_id, 'outline', ST_AsText(geom), 'height', height, 'floors', floors, 'name', name) AS line
    FROM own_portal.external_buildings
    UNION ALL
    SELECT 'stands in', property_id, 0,
           jsonb_build_object('property', property_id, 'building', building_id, 'method', method, 'distance', distance_m, 'block', block_key)
    FROM own_portal.property_buildings
    UNION ALL
    SELECT 'place', place_id, 0, jsonb_build_object('place', place_id) || to_jsonb(p) - 'imported_at' - 'place_id'
    FROM own_portal.external_places p
    UNION ALL
    SELECT 'is ' || source, property_id, rank, to_jsonb(p) - 'resolved_at'
    FROM own_portal.property_places p
    UNION ALL
    SELECT 'photo', property_id || url_key, 0, to_jsonb(p) - 'fetched_at' - 'phash'
    FROM own_portal.property_image_hashes p
) l
ORDER BY kind COLLATE "C", id COLLATE "C", rank
