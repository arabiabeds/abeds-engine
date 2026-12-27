-- What an operator can change of the mapping, one line each: which row it is, and what stands in it.
SELECT 'proposal ' || id AS row, concat_ws(' ', entity_type, id_a, id_b, score, signals, status, decided_by, decided_at IS NOT NULL) AS content
FROM own_portal.mapping_proposals WHERE id >= 9000000
UNION ALL
SELECT 'hotel ' || hotel_id, (to_jsonb(h) - 'hotel_id' - 'created_at' - 'updated_at' - 'geog')::text FROM own_portal.hotels h WHERE hotel_id LIKE 'H9%' OR hotel_id = 'H0000000000'
UNION ALL
SELECT 'member ' || property_id, (to_jsonb(m) - 'property_id' - 'created_at')::text FROM own_portal.hotel_members m WHERE property_id LIKE 'parity-%'
UNION ALL
SELECT 'room ' || room_id, (to_jsonb(r) - 'room_id' - 'created_at')::text FROM own_portal.hotel_rooms r WHERE room_id LIKE 'R9%'
UNION ALL
SELECT 'room member ' || source_room_id, (to_jsonb(m) - 'source_room_id' - 'created_at')::text FROM own_portal.hotel_room_members m WHERE source_room_id LIKE 'parity-%'
UNION ALL
SELECT 'destination ' || destination_id, concat_ws(' ', to_jsonb(d) - 'destination_id' - 'created_at' - 'geometry' - 'centre', ST_AsText(geometry::geometry), ST_AsText(centre::geometry))
FROM own_portal.destinations d WHERE destination_id LIKE 'parity-%'
UNION ALL
SELECT 'destination member ' || region_id, (to_jsonb(m) - 'region_id' - 'created_at')::text FROM own_portal.destination_members m WHERE region_id LIKE 'parity-%'
UNION ALL
SELECT 'merge ' || id, (to_jsonb(m) - 'id' - 'merged_at')::text FROM own_portal.canonical_merges m WHERE id >= 9000000
UNION ALL
SELECT 'split ' || id, (to_jsonb(s) - 'id' - 'split_at')::text FROM own_portal.canonical_splits s WHERE id >= 9000000
UNION ALL
SELECT 'import ' || id, concat_ws(' ', filename, uploaded_by, status, total_rows, committed_rows, force_merge, committed_at IS NOT NULL, rolled_back_at IS NOT NULL)
FROM own_portal.mapping_imports WHERE id >= 9000000
UNION ALL
SELECT 'import ' || import_id || ' line ' || line_no, replace((to_jsonb(r) - 'id' - 'import_id' - 'line_no')::text, ' into ', ' with ')
FROM own_portal.mapping_import_rows r WHERE import_id >= 9000000
